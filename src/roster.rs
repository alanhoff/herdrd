use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    net::SocketAddr,
    time::{Duration, Instant},
};

use anyhow::{Result, ensure};
use iroh::{EndpointAddr, EndpointId, RelayUrl};
use serde::{Deserialize, Serialize};

pub const HEARTBEAT: Duration = Duration::from_secs(5);
pub const GRACE: Duration = Duration::from_secs(30);

pub fn terminal_id(id: &str) -> bool {
    id.strip_prefix('t').is_some_and(|rest| {
        rest.len() <= 32
            && rest.starts_with(|c: char| matches!(c, '1'..='9'))
            && rest
                .bytes()
                .all(|c| b"0123456789bcdfghjkmnpqrstvwxyz".contains(&c))
    })
}

pub fn valid_name(name: &str) -> bool {
    // hc reserves terminal-shaped names, including compact IDs like t1b.
    !terminal_id(name)
        && name.len() <= 32
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"-_.".contains(&c))
}

pub fn retry(attempt: u32, jitter: u32) -> Duration {
    let base = 250 << attempt.min(4);
    Duration::from_millis((base + jitter % base).into())
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    from: String,
    to: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    #[serde(default)]
    groups: BTreeMap<String, BTreeSet<String>>,
    allow: Vec<Rule>,
}

impl Policy {
    pub fn validate(&self) -> Result<()> {
        for (group, names) in &self.groups {
            ensure!(
                valid_name(group) && names.iter().all(|n| valid_name(n)),
                "invalid policy group"
            );
        }
        for rule in &self.allow {
            for selector in [&rule.from, &rule.to] {
                ensure!(
                    valid_name(selector)
                        || selector
                            .strip_prefix('@')
                            .is_some_and(|g| self.groups.contains_key(g)),
                    "invalid policy selector or unknown group"
                );
            }
        }
        Ok(())
    }

    fn allows(&self, from: &str, to: &str) -> bool {
        let matches = |selector: &str, name: &str| {
            selector == name
                || selector
                    .strip_prefix('@')
                    .and_then(|g| self.groups.get(g))
                    .is_some_and(|names| names.contains(name))
        };
        self.allow
            .iter()
            .any(|r| matches(&r.from, from) && matches(&r.to, to))
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Hints {
    pub addresses: Vec<SocketAddr>,
    pub relay: Option<RelayUrl>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Member {
    pub id: EndpointId,
    pub name: String,
    pub hints: Hints,
}

#[derive(Serialize, Deserialize)]
pub struct Roster {
    pub relay: RelayUrl,
    pub members: Vec<Member>,
    pub rebuilding: bool,
    pub policy: Option<Policy>,
    pub revoked: BTreeSet<EndpointId>,
}

impl Roster {
    pub fn validate(&self, origins: &[RelayUrl], id: EndpointId, name: &str) -> Result<()> {
        ensure!(origins.contains(&self.relay), "unexpected relay");
        if let Some(policy) = &self.policy {
            policy.validate()?;
        }
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        for member in &self.members {
            ensure!(
                valid_name(&member.name)
                    && names.insert(&member.name)
                    && ids.insert(member.id)
                    && !self.revoked.contains(&member.id)
                    && member
                        .hints
                        .relay
                        .as_ref()
                        .is_none_or(|r| origins.contains(r)),
                "invalid roster"
            );
        }
        ensure!(
            self.members.iter().any(|m| m.id == id && m.name == name),
            "not in roster"
        );
        Ok(())
    }

    pub fn allows(&self, from: EndpointId, to: EndpointId) -> bool {
        let find = |id| self.members.iter().find(|m| m.id == id);
        match (find(from), find(to)) {
            (Some(a), Some(b)) if from != to => self
                .policy
                .as_ref()
                .is_none_or(|p| p.allows(&a.name, &b.name)),
            _ => false,
        }
    }

    pub fn route(&self, me: EndpointId, id: EndpointId) -> Option<EndpointAddr> {
        if !self.allows(me, id) {
            return None;
        }
        let member = self.members.iter().find(|m| m.id == id)?;
        let relay = member.hints.relay.as_ref().unwrap_or(&self.relay);
        let mut addr = EndpointAddr::new(id).with_relay_url(relay.clone());
        for &ip in &member.hints.addresses {
            addr = addr.with_ip_addr(ip);
        }
        Some(addr)
    }
}

struct Lease {
    member: Member,
    session: usize,
    seen: Instant,
}

pub struct Table {
    server: EndpointId,
    local: Option<Member>,
    leases: BTreeMap<EndpointId, Lease>,
    rebuild_until: Option<Instant>,
}

impl Table {
    pub fn new(server: EndpointId, local: Option<Member>, now: Instant) -> Self {
        Self {
            server,
            local,
            leases: BTreeMap::new(),
            rebuild_until: Some(now + GRACE),
        }
    }

    pub fn snapshot(
        &self,
        relay: RelayUrl,
        policy: Option<Policy>,
        revoked: BTreeSet<EndpointId>,
    ) -> Roster {
        Roster {
            relay,
            members: self
                .local
                .iter()
                .chain(self.leases.values().map(|lease| &lease.member))
                .filter(|m| !revoked.contains(&m.id))
                .cloned()
                .collect(),
            rebuilding: self.rebuild_until.is_some(),
            policy,
            revoked,
        }
    }

    pub fn join(&mut self, member: Member, session: usize, now: Instant) -> Result<()> {
        ensure!(
            member.id != self.server && valid_name(&member.name),
            "invalid member"
        );
        ensure!(
            !self.local.as_ref().is_some_and(|m| m.name == member.name)
                && !self
                    .leases
                    .values()
                    .any(|l| l.member.id != member.id && l.member.name == member.name),
            "name already in use"
        );
        self.leases.insert(
            member.id,
            Lease {
                member,
                session,
                seen: now,
            },
        );
        Ok(())
    }

    pub fn current(&self, id: EndpointId, session: usize) -> bool {
        self.leases.get(&id).is_some_and(|l| l.session == session)
    }

    pub fn heartbeat(
        &mut self,
        id: EndpointId,
        session: usize,
        hints: Hints,
        now: Instant,
    ) -> Result<bool> {
        let Some(lease) = self
            .leases
            .get_mut(&id)
            .filter(|l| l.session == session && now.duration_since(l.seen) < GRACE)
        else {
            anyhow::bail!("stale heartbeat")
        };
        lease.seen = now;
        let changed = lease.member.hints != hints;
        lease.member.hints = hints;
        Ok(changed)
    }

    pub fn leave(&mut self, id: EndpointId, session: usize) -> bool {
        self.current(id, session) && self.leases.remove(&id).is_some()
    }

    pub fn last_seen(&self, id: EndpointId) -> Option<Instant> {
        self.leases.get(&id).map(|lease| lease.seen)
    }

    pub fn maintain(&mut self, now: Instant, hints: Hints, revoked: &BTreeSet<EndpointId>) -> bool {
        let before = self.leases.len();
        self.leases
            .retain(|id, lease| !revoked.contains(id) && now.duration_since(lease.seen) < GRACE);
        let mut changed = before != self.leases.len();
        if self.rebuild_until.is_some_and(|until| now >= until) {
            self.rebuild_until = None;
            changed = true;
        }
        if let Some(local) = &mut self.local {
            changed |= local.hints != hints;
            local.hints = hints;
        }
        changed
    }
}
