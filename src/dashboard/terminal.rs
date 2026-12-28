use std::{
    collections::VecDeque,
    io::{Read, Write},
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use futures_util::StreamExt;
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use serde_json::{Value, json};
use tokio::{
    sync::mpsc,
    time::{MissedTickBehavior, interval},
};
use tokio_util::sync::CancellationToken;
use tokio_websockets::Message;

use super::{
    core::{Core, text},
    stream::{Socket, Workspace, send, send_json},
};
use crate::registry::Pin;

const FRESH: Duration = Duration::from_secs(2);
const OUTPUT_WINDOW: usize = 256 * 1024;
const INTERRUPTED: &str = "Input interrupted. Inspect the screen before continuing.";

enum Input {
    Data(String, Instant),
    Size(PtySize),
    #[cfg(windows)]
    Cursor,
}

fn size(v: &Value) -> Result<PtySize> {
    let dimension = |field: &str| {
        v[field]
            .as_u64()
            .filter(|n| (1..=1000).contains(n))
            .map(|n| n as u16)
            .context("Invalid terminal size")
    };
    Ok(PtySize {
        cols: dimension("cols")?,
        rows: dimension("rows")?,
        ..Default::default()
    })
}

struct Viewer {
    pin: Arc<Pin>,
    stop: CancellationToken,
    address: String,
    observe: bool,
    initial: PtySize,
}

impl Viewer {
    fn run(self, mut input: mpsc::Receiver<Input>, output: mpsc::Sender<Vec<u8>>) -> Result<()> {
        let pair = native_pty_system().openpty(self.initial)?;
        let mut cmd = CommandBuilder::new("hc");
        // portable-pty replaces the hub's PATH with the Windows registry PATH.
        #[cfg(windows)]
        cmd.env(
            "PATH",
            std::env::var_os("PATH").context("Missing PATH for hc")?,
        );
        cmd.arg("attach");
        if self.observe {
            cmd.arg("--observe");
        }
        cmd.args(["--history", "500", &self.address]);
        cmd.env("TERM", "xterm-256color");
        let mut reader = pair.master.try_clone_reader()?;
        let mut writer = pair.master.take_writer()?;
        ensure!(
            !self.stop.is_cancelled() && self.pin.valid(),
            "Machine disconnected"
        );
        let mut child = pair.slave.spawn_command(cmd)?;
        drop(pair.slave);
        // A full PTY can block write_all. The writer cannot be the only way to stop hc attach.
        let stop = self.stop.clone();
        let reaper = tokio::spawn(async move {
            stop.cancelled().await;
            tokio::task::spawn_blocking(move || -> std::io::Result<()> {
                if !matches!(child.try_wait(), Ok(Some(_))) {
                    let _ = child.kill();
                    child.wait()?;
                }
                Ok(())
            })
            .await?
        });
        let reader_thread = std::thread::spawn(move || {
            let mut buf = [0; 16384];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 || output.blocking_send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        let result = (|| -> Result<()> {
            while let Some(command) = input.blocking_recv() {
                if self.stop.is_cancelled() {
                    break;
                }
                match command {
                    #[cfg(windows)]
                    Input::Cursor => writer.write_all(b"\x1b[1;1R")?,
                    _ if self.observe || !self.pin.valid() => bail!("{INTERRUPTED}"),
                    Input::Size(dimensions) => pair.master.resize(dimensions)?,
                    Input::Data(data, issued) => {
                        ensure!(issued.elapsed() <= FRESH, "{INTERRUPTED}");
                        writer.write_all(data.as_bytes())?;
                        writer.flush()?;
                    }
                }
            }
            Ok(())
        })();
        self.stop.cancel();
        // UnixMasterWriter sends newline and EOF on drop. Never let hc forward them.
        let reaped = tokio::runtime::Handle::current().block_on(reaper);
        drop(writer);
        drop(pair.master);
        let _ = reader_thread.join();
        reaped??;
        result
    }
}

pub(super) async fn view(hub: &Arc<Workspace>, ws: &mut Socket, start: Value) -> Result<()> {
    let target = serde_json::from_value(start["target"].clone())?;
    let pin = Arc::new(hub.pin(&target, false)?);
    let terminal = text(&start, "terminal")?;
    let observe = start["observe"].as_bool().context("Choose a viewer mode")?;
    use super::stream::{Viewer as Mode, view_key};
    let _view = hub.viewing(
        view_key(start["workspace"].as_str(), &pin, terminal)?,
        if observe {
            Mode::Observe
        } else {
            Mode::Interactive
        },
    )?;
    let mut core = Core::open().await?;
    let facts = core
        .call(&pin, "terminal.get", json!({"terminal":terminal}))
        .await?;
    ensure!(facts["state"] == "live", "Program finished");
    ensure!(!facts["pid"].is_null(), "Waiting for program recovery");
    let address = pin
        .name
        .as_ref()
        .map_or_else(|| terminal.to_owned(), |n| format!("{n}/{terminal}"));
    ensure!(facts["address"] == address, "Terminal changed");
    drop(core);
    let stop = CancellationToken::new();
    let guard = stop.clone().drop_guard();
    let viewer = Viewer {
        pin: pin.clone(),
        stop,
        address,
        observe,
        initial: size(if observe { &facts } else { &start })?,
    };
    let (input_tx, input) = mpsc::channel(32);
    let (output, mut rx) = mpsc::channel(8);
    let worker = hub.tasks.spawn_blocking(move || viewer.run(input, output));

    let mut heartbeat = interval(Duration::from_secs(1));
    heartbeat.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut tokens = VecDeque::new();
    let mut next = 1;
    let mut outstanding = 0;
    let mut last_ack = Instant::now();
    let mut ready = false;
    // hc replays history on each attach. ED 3 replaces it without blanking the screen.
    let mut setup = b"\x1b[3J".to_vec();
    let opening = Instant::now();
    #[cfg(windows)]
    let mut cursor = true;
    loop {
        tokio::select! {
            _ = pin.invalidated() => bail!("Machine disconnected"),
            _ = heartbeat.tick() => {
                ensure!(hub.active() && pin.valid(), "Machine disconnected");
                ensure!(last_ack.elapsed() < Duration::from_secs(20), "Viewer stopped responding");
                if !ready {
                    ensure!(opening.elapsed() < Duration::from_secs(10), "Terminal did not finish attaching");
                    continue;
                }
                let key = data_encoding::HEXLOWER.encode(&rand::random::<[u8;16]>());
                tokens.push_back((key.clone(), Instant::now()));
                if tokens.len()>3 { tokens.pop_front(); }
                send_json(ws,json!({"token":key,"generation":target.generation,"observe":observe})).await?;
            }
            value = rx.recv(), if outstanding < OUTPUT_WINDOW => {
                let Some(mut data) = value else {
                    // Reader EOF can be a consequence of rejecting queued input.
                    drop(guard);
                    drop(input_tx);
                    worker.await??;
                    send_json(ws,json!({"ended":true})).await?;
                    return Ok(());
                };
                // INHERIT_CURSOR asks once, after spawning hc but before it can read input.
                #[cfg(windows)]
                if cursor {
                    ensure!(data == b"\x1b[6n", "Unexpected console initialization");
                    cursor = false;
                    input_tx.try_send(Input::Cursor)?;
                    continue;
                }
                // hc enables focus reports after the display probe and a successful attach.
                // ConPTY also emits a focus mode before hc even starts.
                if !ready {
                    setup.extend_from_slice(&data);
                    if !setup.windows(5).position(|s| s == b"\x1b[16t")
                        .is_some_and(|i| setup[i..].windows(9).any(|s| s.starts_with(b"\x1b[?1004h"))) {
                        ensure!(setup.len() < 65536, "Invalid terminal initialization");
                        continue;
                    }
                    // Send the history and first screen in one paint, not a flash per PTY read.
                    let _ = tokio::time::timeout(Duration::from_millis(16), async {
                        while setup.len() < OUTPUT_WINDOW {
                            let Some(chunk) = rx.recv().await else { break };
                            setup.extend_from_slice(&chunk);
                        }
                    }).await;
                    data = std::mem::take(&mut setup);
                    ready = true;
                    heartbeat.reset_immediately();
                }
                outstanding += data.len();
                send(ws,Message::binary(data)).await?;
            }
            message = ws.next() => {
                let message = message.context("Viewer closed")??;
                if message.is_close() { return Ok(()); }
                if !message.is_text() { continue; }
                let v: Value = serde_json::from_str(message.as_text().unwrap())?;
                if let Some(ack) = v["ack"].as_u64() {
                    ensure!(ack <= outstanding as u64, "Invalid output acknowledgement");
                    outstanding -= ack as usize;
                    if outstanding == 0 || ack > 0 { last_ack = Instant::now(); }
                    continue;
                }
                ensure!(!observe && pin.valid() && hub.active(), "Observer is read-only");
                let issued = tokens.iter().find(|(key,_)| v["token"] == *key).map(|(_,at)| *at).context(INTERRUPTED)?;
                ensure!(issued.elapsed() <= FRESH && v["generation"] == target.generation && v["batch"] == next, "{INTERRUPTED}");
                next += 1;
                let input = if let Some(data) = v["data"].as_str() {
                    ensure!(data.len() <= 65536, "Paste too large");
                    Input::Data(data.to_owned(), issued)
                } else { Input::Size(size(&v)?) };
                input_tx.try_send(input).map_err(|_|anyhow::anyhow!(INTERRUPTED))?;
            }
        }
    }
}
