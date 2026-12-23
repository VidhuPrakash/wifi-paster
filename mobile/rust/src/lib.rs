//! The one door between Kotlin and Rust: `Core.call(json) -> json`.
mod app;

use jni::objects::{JClass, JString};
use jni::sys::jstring;
use jni::JNIEnv;
use serde_json::{json, Value};

fn answer(request: &str) -> String {
    // A panic must not unwind into Java.
    let outcome = std::panic::catch_unwind(|| {
        let request: Value = serde_json::from_str(request)?;
        app::call(&request)
    });
    match outcome {
        Ok(Ok(value)) => value,
        Ok(Err(e)) => json!({ "error": format!("{e:#}") }),
        Err(_) => json!({ "error": "internal error" }),
    }
    .to_string()
}

#[no_mangle]
pub extern "system" fn Java_com_wifipaster_Core_call<'l>(
    mut env: JNIEnv<'l>,
    _class: JClass<'l>,
    request: JString<'l>,
) -> jstring {
    let request: String = env.get_string(&request).map(Into::into).unwrap_or_default();
    env.new_string(answer(&request))
        .map_or(std::ptr::null_mut(), |s| s.into_raw())
}
