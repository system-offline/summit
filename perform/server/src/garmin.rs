//! Garmin watch music sync (was src/summit/sync/garmin.py + mtp.py). Being ported: libmtp bundled in the app.

use std::sync::Arc;

use serde_json::{json, Value};

use crate::{ApiError, Inner};

pub fn mtp_available() -> bool {
    false
}

pub fn status() -> Value {
    json!({"id": "garmin", "name": "Garmin", "kind": "Watch", "connected": false, "detail": "Plug the watch in with its USB cable"})
}

pub fn action(_inner: &Arc<Inner>, _action: &str, _body: &Value) -> Result<Value, ApiError> {
    Err(ApiError::new(501, "Garmin sync is being moved into the app"))
}
