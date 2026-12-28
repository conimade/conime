use std::panic::{catch_unwind, AssertUnwindSafe};

use conime_core::Core;
use jni::objects::{GlobalRef, JByteBuffer, JObject, JString};
use jni::sys::{jboolean, jint, jintArray, jlong, jobjectArray, jstring, JNI_FALSE, JNI_TRUE};
use jni::JNIEnv;

struct NativeHandle {
    core: Core<'static>,
    _buffer: GlobalRef,
}

fn handle_ref<'a>(handle: jlong) -> Option<&'a mut NativeHandle> {
    if handle == 0 {
        None
    } else {
        Some(unsafe { &mut *(handle as *mut NativeHandle) })
    }
}

fn jstring_to_utf16(env: &JNIEnv, value: &JString) -> Vec<u16> {
    if value.is_null() {
        return Vec::new();
    }
    unsafe {
        let raw = env.get_raw();
        let table = *raw;
        let length = match (*table).GetStringLength {
            Some(method) => method(raw, value.as_raw()),
            None => return Vec::new(),
        };
        if length <= 0 {
            return Vec::new();
        }
        let mut is_copy: jboolean = JNI_FALSE;
        let chars = match (*table).GetStringChars {
            Some(method) => method(raw, value.as_raw(), &mut is_copy),
            None => return Vec::new(),
        };
        if chars.is_null() {
            return Vec::new();
        }
        let units = std::slice::from_raw_parts(chars, length as usize).to_vec();
        if let Some(method) = (*table).ReleaseStringChars {
            method(raw, value.as_raw(), chars);
        }
        units
    }
}

fn new_jstring(env: &JNIEnv, units: &[u16]) -> jstring {
    unsafe {
        let raw = env.get_raw();
        let table = *raw;
        match (*table).NewString {
            Some(method) => {
                method(raw, units.as_ptr(), units.len() as i32) as jstring
            }
            None => std::ptr::null_mut(),
        }
    }
}

fn new_string_array(env: &mut JNIEnv, values: &[String]) -> jobjectArray {
    let string_class = match env.find_class("java/lang/String") {
        Ok(value) => value,
        Err(_) => return std::ptr::null_mut(),
    };
    let array = match env.new_object_array(values.len() as i32, string_class, JObject::null()) {
        Ok(value) => value,
        Err(_) => return std::ptr::null_mut(),
    };
    for (index, value) in values.iter().enumerate() {
        let units: Vec<u16> = value.encode_utf16().collect();
        let raw = new_jstring(env, &units);
        if raw.is_null() {
            return std::ptr::null_mut();
        }
        let element = unsafe { JObject::from_raw(raw) };
        if env
            .set_object_array_element(&array, index as i32, &element)
            .is_err()
        {
            return std::ptr::null_mut();
        }
    }
    array.into_raw()
}

fn new_int_array(env: &mut JNIEnv, values: &[u32]) -> jintArray {
    let array = match env.new_int_array(values.len() as i32) {
        Ok(value) => value,
        Err(_) => return std::ptr::null_mut(),
    };
    if !values.is_empty() {
        let as_i32: Vec<jint> = values.iter().map(|&value| value as jint).collect();
        if env.set_int_array_region(&array, 0, &as_i32).is_err() {
            return std::ptr::null_mut();
        }
    }
    array.into_raw() as jintArray
}

#[no_mangle]
pub extern "system" fn Java_com_conime_ime_input_NativeCore_nativeCreate<'local>(
    env: JNIEnv<'local>,
    _this: JObject<'local>,
    buffer: JByteBuffer<'local>,
) -> jlong {
    catch_unwind(AssertUnwindSafe(|| {
        if buffer.is_null() {
            return 0;
        }
        let address = match env.get_direct_buffer_address(&buffer) {
            Ok(value) if !value.is_null() => value,
            _ => return 0,
        };
        let capacity = match env.get_direct_buffer_capacity(&buffer) {
            Ok(value) if value > 0 => value,
            _ => return 0,
        };
        let data: &'static [u8] = unsafe { std::slice::from_raw_parts(address, capacity) };
        let core = match Core::new(data) {
            Some(value) => value,
            None => return 0,
        };
        let global = match env.new_global_ref(&buffer) {
            Ok(value) => value,
            Err(_) => return 0,
        };
        let handle = Box::new(NativeHandle {
            core,
            _buffer: global,
        });
        Box::into_raw(handle) as jlong
    }))
    .unwrap_or(0)
}

#[no_mangle]
pub extern "system" fn Java_com_conime_ime_input_NativeCore_nativeDestroy<'local>(
    _env: JNIEnv<'local>,
    _this: JObject<'local>,
    handle: jlong,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if handle != 0 {
            unsafe {
                drop(Box::from_raw(handle as *mut NativeHandle));
            }
        }
    }));
}

#[no_mangle]
pub extern "system" fn Java_com_conime_ime_input_NativeCore_nativeCandidates<'local>(
    mut env: JNIEnv<'local>,
    _this: JObject<'local>,
    handle: jlong,
    prefix: JString<'local>,
    traditional: jboolean,
) -> jintArray {
    catch_unwind(AssertUnwindSafe(|| {
        let native = match handle_ref(handle) {
            Some(value) => value,
            None => return std::ptr::null_mut(),
        };
        let text = jstring_to_utf16(&env, &prefix);
        let candidates = native.core.candidates(&text, traditional != JNI_FALSE);
        new_int_array(&mut env, &candidates)
    }))
    .unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub extern "system" fn Java_com_conime_ime_input_NativeCore_nativeAllCandidates<'local>(
    mut env: JNIEnv<'local>,
    _this: JObject<'local>,
    handle: jlong,
) -> jintArray {
    catch_unwind(AssertUnwindSafe(|| {
        let native = match handle_ref(handle) {
            Some(value) => value,
            None => return std::ptr::null_mut(),
        };
        let points = native.core.all_candidates();
        new_int_array(&mut env, &points)
    }))
    .unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub extern "system" fn Java_com_conime_ime_input_NativeCore_nativeIsPrefix<'local>(
    env: JNIEnv<'local>,
    _this: JObject<'local>,
    handle: jlong,
    prefix: JString<'local>,
) -> jboolean {
    catch_unwind(AssertUnwindSafe(|| {
        let native = match handle_ref(handle) {
            Some(value) => value,
            None => return JNI_FALSE,
        };
        let text = jstring_to_utf16(&env, &prefix);
        if native.core.is_prefix(&text) {
            JNI_TRUE
        } else {
            JNI_FALSE
        }
    }))
    .unwrap_or(JNI_FALSE)
}

#[no_mangle]
pub extern "system" fn Java_com_conime_ime_input_NativeCore_nativeToOutput<'local>(
    env: JNIEnv<'local>,
    _this: JObject<'local>,
    handle: jlong,
    text: JString<'local>,
    direction: jint,
) -> jstring {
    catch_unwind(AssertUnwindSafe(|| {
        let native = match handle_ref(handle) {
            Some(value) => value,
            None => return text.into_raw() as jstring,
        };
        let input = jstring_to_utf16(&env, &text);
        match native.core.to_output(&input, direction) {
            Some(output) => new_jstring(&env, &output),
            None => text.into_raw() as jstring,
        }
    }))
    .unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub extern "system" fn Java_com_conime_ime_input_NativeCore_nativeSetLearned<'local>(
    env: JNIEnv<'local>,
    _this: JObject<'local>,
    handle: jlong,
    key: JString<'local>,
    chars: JString<'local>,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let native = match handle_ref(handle) {
            Some(value) => value,
            None => return,
        };
        let key = jstring_to_utf16(&env, &key);
        let chars = jstring_to_utf16(&env, &chars);
        native.core.set_learned(&key, &chars);
    }));
}

#[no_mangle]
pub extern "system" fn Java_com_conime_ime_input_NativeCore_nativeClearLearned<'local>(
    _env: JNIEnv<'local>,
    _this: JObject<'local>,
    handle: jlong,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if let Some(native) = handle_ref(handle) {
            native.core.clear_learned();
        }
    }));
}

#[no_mangle]
pub extern "system" fn Java_com_conime_ime_input_NativeCore_nativeLearn<'local>(
    env: JNIEnv<'local>,
    _this: JObject<'local>,
    handle: jlong,
    buffer: JString<'local>,
    code_point: jint,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let native = match handle_ref(handle) {
            Some(value) => value,
            None => return,
        };
        let buffer = jstring_to_utf16(&env, &buffer);
        native.core.learn(&buffer, code_point as u32);
    }));
}

#[no_mangle]
pub extern "system" fn Java_com_conime_ime_input_NativeCore_nativeSetLearningEnabled<'local>(
    _env: JNIEnv<'local>,
    _this: JObject<'local>,
    handle: jlong,
    enabled: jboolean,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if let Some(native) = handle_ref(handle) {
            native.core.set_learning_enabled(enabled != JNI_FALSE);
        }
    }));
}

#[no_mangle]
pub extern "system" fn Java_com_conime_ime_input_NativeCore_nativeEnglish<'local>(
    mut env: JNIEnv<'local>,
    _this: JObject<'local>,
    handle: jlong,
    prefix: JString<'local>,
    limit: jint,
) -> jobjectArray {
    catch_unwind(AssertUnwindSafe(|| {
        let native = match handle_ref(handle) {
            Some(value) => value,
            None => return new_string_array(&mut env, &[]),
        };
        let prefix_units = jstring_to_utf16(&env, &prefix);
        let prefix_text = String::from_utf16_lossy(&prefix_units);
        let result = native.core.english(&prefix_text, limit);
        new_string_array(&mut env, &result)
    }))
    .unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub extern "system" fn Java_com_conime_ime_input_NativeCore_nativeCleanVoiceText<'local>(
    env: JNIEnv<'local>,
    _this: JObject<'local>,
    text: JString<'local>,
    chinese: jboolean,
) -> jstring {
    let cleaned = catch_unwind(AssertUnwindSafe(|| {
        let units = jstring_to_utf16(&env, &text);
        let input = String::from_utf16_lossy(&units);
        conime_core::clean_voice_text(&input, chinese != JNI_FALSE)
    }))
    .unwrap_or_default();
    let units: Vec<u16> = cleaned.encode_utf16().collect();
    new_jstring(&env, &units)
}

#[no_mangle]
pub extern "system" fn Java_com_conime_ime_input_NativeCore_nativeCleanVoiceSegment<'local>(
    env: JNIEnv<'local>,
    _this: JObject<'local>,
    text: JString<'local>,
    chinese: jboolean,
    is_forced_cut: jboolean,
) -> jstring {
    let cleaned = catch_unwind(AssertUnwindSafe(|| {
        let units = jstring_to_utf16(&env, &text);
        let input = String::from_utf16_lossy(&units);
        conime_core::clean_voice_segment(
            &input,
            chinese != JNI_FALSE,
            is_forced_cut != JNI_FALSE,
        )
    }))
    .unwrap_or_default();
    let units: Vec<u16> = cleaned.encode_utf16().collect();
    new_jstring(&env, &units)
}

#[no_mangle]
pub extern "system" fn Java_com_conime_ime_input_NativeCore_nativeLoadVoiceLearner<'local>(
    env: JNIEnv<'local>,
    _this: JObject<'local>,
    handle: jlong,
    path: JString<'local>,
) -> jboolean {
    catch_unwind(AssertUnwindSafe(|| {
        let native = match handle_ref(handle) {
            Some(value) => value,
            None => return JNI_FALSE,
        };
        let units = jstring_to_utf16(&env, &path);
        let path = String::from_utf16_lossy(&units);
        if path.is_empty() {
            return JNI_FALSE;
        }
        if native.core.load_voice_learner(&path) {
            JNI_TRUE
        } else {
            JNI_FALSE
        }
    }))
    .unwrap_or(JNI_FALSE)
}

#[no_mangle]
pub extern "system" fn Java_com_conime_ime_input_NativeCore_nativeVoiceCommitted<'local>(
    env: JNIEnv<'local>,
    _this: JObject<'local>,
    handle: jlong,
    text: JString<'local>,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let Some(native) = handle_ref(handle) else {
            return;
        };
        let units = jstring_to_utf16(&env, &text);
        let text = String::from_utf16_lossy(&units);
        native.core.on_voice_committed(&text);
    }));
}

#[no_mangle]
pub extern "system" fn Java_com_conime_ime_input_NativeCore_nativeVoiceBackspace<'local>(
    _env: JNIEnv<'local>,
    _this: JObject<'local>,
    handle: jlong,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if let Some(native) = handle_ref(handle) {
            native.core.on_backspace();
        }
    }));
}

#[no_mangle]
pub extern "system" fn Java_com_conime_ime_input_NativeCore_nativeVoiceManualCommit<'local>(
    env: JNIEnv<'local>,
    _this: JObject<'local>,
    handle: jlong,
    text: JString<'local>,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let Some(native) = handle_ref(handle) else {
            return;
        };
        let units = jstring_to_utf16(&env, &text);
        let text = String::from_utf16_lossy(&units);
        native.core.on_manual_commit(&text);
    }));
}

#[no_mangle]
pub extern "system" fn Java_com_conime_ime_input_NativeCore_nativeVoiceFlush<'local>(
    _env: JNIEnv<'local>,
    _this: JObject<'local>,
    handle: jlong,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if let Some(native) = handle_ref(handle) {
            native.core.flush_voice_learner();
        }
    }));
}

#[no_mangle]
pub extern "system" fn Java_com_conime_ime_input_NativeCore_nativeVoiceSave<'local>(
    _env: JNIEnv<'local>,
    _this: JObject<'local>,
    handle: jlong,
) -> jboolean {
    catch_unwind(AssertUnwindSafe(|| match handle_ref(handle) {
        Some(native) => {
            if native.core.save_voice_learner() {
                JNI_TRUE
            } else {
                JNI_FALSE
            }
        }
        None => JNI_FALSE,
    }))
    .unwrap_or(JNI_FALSE)
}

#[no_mangle]
pub extern "system" fn Java_com_conime_ime_input_NativeCore_nativeVoiceClear<'local>(
    _env: JNIEnv<'local>,
    _this: JObject<'local>,
    handle: jlong,
) -> jboolean {
    catch_unwind(AssertUnwindSafe(|| match handle_ref(handle) {
        Some(native) => {
            if native.core.clear_voice_learner() {
                JNI_TRUE
            } else {
                JNI_FALSE
            }
        }
        None => JNI_FALSE,
    }))
    .unwrap_or(JNI_FALSE)
}

#[no_mangle]
pub extern "system" fn Java_com_conime_ime_input_NativeCore_nativeVoiceEntries<'local>(
    env: JNIEnv<'local>,
    _this: JObject<'local>,
    handle: jlong,
    offset: jint,
    limit: jint,
) -> jstring {
    let encoded = catch_unwind(AssertUnwindSafe(|| {
        let Some(native) = handle_ref(handle) else {
            return String::new();
        };
        if offset < 0 || limit <= 0 {
            return String::new();
        }
        let entries = native
            .core
            .voice_learner_entries(offset as usize, (limit as usize).min(300));
        let mut out = String::new();
        for entry in entries {
            if !out.is_empty() {
                out.push('\u{001E}');
            }
            out.push_str(&entry.wrong);
            out.push('\u{001F}');
            out.push_str(&entry.correct);
            out.push('\u{001F}');
            out.push_str(&entry.weight.to_string());
            out.push('\u{001F}');
            out.push_str(&entry.last_seq.to_string());
        }
        out
    }))
    .unwrap_or_default();
    let units: Vec<u16> = encoded.encode_utf16().collect();
    new_jstring(&env, &units)
}

#[no_mangle]
pub extern "system" fn Java_com_conime_ime_input_NativeCore_nativeVoiceRemoveEntry<'local>(
    env: JNIEnv<'local>,
    _this: JObject<'local>,
    handle: jlong,
    wrong: JString<'local>,
) -> jboolean {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(native) = handle_ref(handle) else {
            return JNI_FALSE;
        };
        let units = jstring_to_utf16(&env, &wrong);
        let wrong = String::from_utf16_lossy(&units);
        if wrong.is_empty() {
            return JNI_FALSE;
        }
        if native.core.remove_voice_learner_entry(&wrong) {
            JNI_TRUE
        } else {
            JNI_FALSE
        }
    }))
    .unwrap_or(JNI_FALSE)
}

#[no_mangle]
pub extern "system" fn Java_com_conime_ime_input_NativeCore_nativeCorrectVoiceText<'local>(
    env: JNIEnv<'local>,
    _this: JObject<'local>,
    handle: jlong,
    text: JString<'local>,
) -> jstring {
    let corrected = catch_unwind(AssertUnwindSafe(|| {
        let units = jstring_to_utf16(&env, &text);
        let input = String::from_utf16_lossy(&units);
        match handle_ref(handle) {
            Some(native) => native.core.apply_voice_correction(&input),
            None => input,
        }
    }))
    .unwrap_or_default();
    let units: Vec<u16> = corrected.encode_utf16().collect();
    new_jstring(&env, &units)
}

#[no_mangle]
pub extern "system" fn Java_com_conime_ime_input_NativeCore_nativeCleanVoiceSegmentLearned<'local>(
    env: JNIEnv<'local>,
    _this: JObject<'local>,
    handle: jlong,
    text: JString<'local>,
    chinese: jboolean,
    is_forced_cut: jboolean,
) -> jstring {
    let cleaned = catch_unwind(AssertUnwindSafe(|| {
        let units = jstring_to_utf16(&env, &text);
        let input = String::from_utf16_lossy(&units);
        match handle_ref(handle) {
            Some(native) => native.core.clean_voice_segment_learned(
                &input,
                chinese != JNI_FALSE,
                is_forced_cut != JNI_FALSE,
            ),
            None => conime_core::clean_voice_segment(
                &input,
                chinese != JNI_FALSE,
                is_forced_cut != JNI_FALSE,
            ),
        }
    }))
    .unwrap_or_default();
    let units: Vec<u16> = cleaned.encode_utf16().collect();
    new_jstring(&env, &units)
}

#[no_mangle]
pub extern "system" fn Java_com_conime_ime_input_NativeCore_nativeMergeSegmentOverlap<'local>(
    env: JNIEnv<'local>,
    _this: JObject<'local>,
    prev_tail: JString<'local>,
    curr_text: JString<'local>,
) -> jstring {
    let merged = catch_unwind(AssertUnwindSafe(|| {
        let prev_units = jstring_to_utf16(&env, &prev_tail);
        let curr_units = jstring_to_utf16(&env, &curr_text);
        let prev = String::from_utf16_lossy(&prev_units);
        let curr = String::from_utf16_lossy(&curr_units);
        conime_core::merge_segment_overlap(&prev, &curr)
    }))
    .unwrap_or_default();
    let units: Vec<u16> = merged.encode_utf16().collect();
    new_jstring(&env, &units)
}
