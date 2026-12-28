use nsh_core::prelude::*;

#[native_module("herdr-browser")]
fn register(registry: &mut Registry) {
    registry.module::<Browser>();
}

/// Browser capabilities that are not available to NSH screens.
#[module]
pub struct Browser;

#[cfg(target_arch = "wasm32")]
mod page {
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen(module = "/src/browser.js")]
    extern "C" {
        #[wasm_bindgen(catch)]
        pub async fn browser_call(
            action: &str,
            options: &str,
            data: Vec<u8>,
        ) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(catch)]
        pub async fn file_slice(id: &str, offset: f64, length: u32) -> Result<JsValue, JsValue>;
        pub fn browser_events() -> String;
    }

    pub fn error(value: JsValue) -> String {
        value
            .as_string()
            .unwrap_or_else(|| "Browser operation failed".into())
    }
}

#[module]
impl Browser {
    /// Return queued file drops and page connectivity changes.
    pub fn events() -> String {
        #[cfg(target_arch = "wasm32")]
        return page::browser_events();
        #[cfg(not(target_arch = "wasm32"))]
        String::new()
    }

    /// Perform a browser operation without exposing DOM objects to the app.
    pub async fn call(action: String, options: String, data: Vec<u8>) -> Result<String, String> {
        #[cfg(target_arch = "wasm32")]
        return page::browser_call(&action, &options, data)
            .await
            .map_err(page::error)?
            .as_string()
            .ok_or_else(|| "Invalid browser response".to_owned());
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (action, options, data);
            Err("Open the dashboard in a browser".into())
        }
    }

    /// Read a single bounded range of a browser file.
    pub async fn read(id: String, offset: f64, length: u32) -> Result<Vec<u8>, String> {
        #[cfg(target_arch = "wasm32")]
        {
            let bytes = page::file_slice(&id, offset, length)
                .await
                .map_err(page::error)?;
            Ok(js_sys::Uint8Array::new(&bytes).to_vec())
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (id, offset, length);
            Err("Open the dashboard in a browser".into())
        }
    }
}
