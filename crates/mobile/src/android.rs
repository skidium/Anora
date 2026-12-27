//! `Core.kt`'s native functions.

use jni::JNIEnv;
use jni::objects::{GlobalRef, JClass, JFloatArray, JObject, JString};
use jni::sys::jstring;
use std::sync::OnceLock;

/// The sound output finds the phone's settings through this, so it comes first.
#[unsafe(no_mangle)]
extern "system" fn Java_com_anora_music_Core_start(env: JNIEnv, _: JClass, context: JObject) {
    // Kept for as long as the app runs: `ndk_context` holds only the pointer.
    static CONTEXT: OnceLock<GlobalRef> = OnceLock::new();
    let (Ok(vm), Ok(context)) = (env.get_java_vm(), env.new_global_ref(context)) else { return };
    CONTEXT.get_or_init(|| {
        // SAFETY: both pointers stay valid until the process ends, and this runs once.
        unsafe { ndk_context::initialize_android_context(vm.get_java_vm_pointer().cast(), context.as_obj().as_raw().cast()) };
        context
    });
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
