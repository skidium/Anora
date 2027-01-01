//! `Core.kt`'s native functions.

use jni::JNIEnv;
use jni::objects::{GlobalRef, JClass, JFloatArray, JObject, JString};
use jni::sys::jstring;
use jni::{JavaVM, objects::JValue};
use std::sync::OnceLock;

/// The sound output finds the phone's settings through this, so it comes first.
#[unsafe(no_mangle)]
extern "system" fn Java_com_anora_music_Core_start(mut env: JNIEnv, _: JClass, context: JObject) {
    // Kept for as long as the app runs: `ndk_context` holds only the pointer.
    static CONTEXT: OnceLock<GlobalRef> = OnceLock::new();
    let (Ok(vm), Ok(context)) = (env.get_java_vm(), env.new_global_ref(context)) else { return };
    CONTEXT.get_or_init(|| {
        // SAFETY: both pointers stay valid until the process ends, and this runs once.
        unsafe { ndk_context::initialize_android_context(vm.get_java_vm_pointer().cast(), context.as_obj().as_raw().cast()) };
        context
    });
    // Found now: later threads, started by Rust, can't look up the app's own classes.
    let vault = env.find_class("com/anora/music/Vault").and_then(|c| env.new_global_ref(c));
    if let (Ok(vm), Ok(vault)) = (env.get_java_vm(), vault) {
        let _ = VAULT.set((vm, vault));
        let _ = storage::keyring::VAULT.set(vault_ask);
    }
}

static VAULT: OnceLock<(JavaVM, GlobalRef)> = OnceLock::new();

/// `Vault.kt`, where the sign-ins are kept.
fn vault_ask(name: &str, value: Option<&str>) -> Result<String, String> {
    let (vm, vault) = VAULT.get().ok_or("no secure storage")?;
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let answer = env.with_local_frame(8, |env| -> jni::errors::Result<Option<String>> {
        let name = JObject::from(env.new_string(name)?);
        let value = value.map_or(Ok(JObject::null()), |v| env.new_string(v).map(JObject::from))?;
        let class: &JClass = vault.as_obj().into();
        let args = [JValue::Object(&name), JValue::Object(&value)];
        let answer = env.call_static_method(class, "ask", "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;", &args)?.l()?;
        if answer.is_null() { Ok(None) } else { Ok(Some(env.get_string(&JString::from(answer))?.into())) }
    });
    if answer.is_err() {
        let _ = env.exception_clear();
    }
    answer.map_err(|e| e.to_string())?.ok_or_else(|| "nothing saved".into())
}

#[unsafe(no_mangle)]
extern "system" fn Java_com_anora_music_Core_answer(mut env: JNIEnv, _: JClass, request: JString) -> jstring {
    let request = env.get_string(&request).map(String::from).unwrap_or_default();
    env.new_string(crate::answer(&request)).map_or(std::ptr::null_mut(), |s| s.into_raw())
}

#[unsafe(no_mangle)]
extern "system" fn Java_com_anora_music_Core_levels(env: JNIEnv, _: JClass, out: JFloatArray) {
    // Too short an array throws in Kotlin.
    let _ = env.set_float_array_region(&out, 0, &audio::levels());
}
