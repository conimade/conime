#include <jni.h>

#include <cstdint>
#include <memory>
#include <string>

#include "core.h"

namespace {

struct NativeHandle {
    conime::Core* core = nullptr;
    jobject buffer = nullptr;
};

NativeHandle* FromHandle(jlong handle) {
    return reinterpret_cast<NativeHandle*>(handle);
}

std::u16string ToUtf16(JNIEnv* env, jstring value) {
    if (value == nullptr) return {};
    const jsize length = env->GetStringLength(value);
    const jchar* chars = env->GetStringChars(value, nullptr);
    if (chars == nullptr) return {};
    std::u16string out(reinterpret_cast<const char16_t*>(chars), size_t(length));
    env->ReleaseStringChars(value, chars);
    return out;
}

jstring ToJavaString(JNIEnv* env, const std::u16string& value) {
    return env->NewString(reinterpret_cast<const jchar*>(value.data()),
                          jsize(value.size()));
}

}  // namespace

extern "C" {

JNIEXPORT jlong JNICALL
Java_com_conime_ime_input_NativeCore_nativeCreate(JNIEnv* env, jobject /*thiz*/,
                                                  jobject buffer) {
    if (buffer == nullptr) return 0;
    auto* address = static_cast<const uint8_t*>(env->GetDirectBufferAddress(buffer));
    const jlong capacity = env->GetDirectBufferCapacity(buffer);
    if (address == nullptr || capacity <= 0) return 0;

    std::unique_ptr<conime::Core> core =
        conime::Core::Create(address, size_t(capacity));
    if (!core) return 0;

    auto* handle = new NativeHandle();
    handle->core = core.release();
    handle->buffer = env->NewGlobalRef(buffer);
    return reinterpret_cast<jlong>(handle);
}

JNIEXPORT void JNICALL
Java_com_conime_ime_input_NativeCore_nativeDestroy(JNIEnv* env, jobject /*thiz*/,
                                                   jlong handle) {
    NativeHandle* native = FromHandle(handle);
    if (native == nullptr) return;
    if (native->buffer != nullptr) env->DeleteGlobalRef(native->buffer);
    delete native->core;
    delete native;
}

JNIEXPORT jintArray JNICALL
Java_com_conime_ime_input_NativeCore_nativeCandidates(JNIEnv* env, jobject /*thiz*/,
                                                      jlong handle, jstring prefix,
                                                      jboolean traditional) {
    NativeHandle* native = FromHandle(handle);
    if (native == nullptr || native->core == nullptr) return nullptr;
    const std::u16string text = ToUtf16(env, prefix);
    const std::vector<uint32_t> candidates =
        native->core->Candidates(text, traditional != JNI_FALSE);
    jintArray result = env->NewIntArray(jsize(candidates.size()));
    if (result != nullptr && !candidates.empty()) {
        env->SetIntArrayRegion(result, 0, jsize(candidates.size()),
                               reinterpret_cast<const jint*>(candidates.data()));
    }
    return result;
}

JNIEXPORT jintArray JNICALL
Java_com_conime_ime_input_NativeCore_nativeAllCandidates(JNIEnv* env, jobject /*thiz*/,
                                                          jlong handle) {
    NativeHandle* native = FromHandle(handle);
    if (native == nullptr || native->core == nullptr) return nullptr;
    const std::vector<uint32_t> points = native->core->AllCandidates();
    jintArray result = env->NewIntArray(jsize(points.size()));
    if (result != nullptr && !points.empty()) {
        env->SetIntArrayRegion(result, 0, jsize(points.size()),
                               reinterpret_cast<const jint*>(points.data()));
    }
    return result;
}

JNIEXPORT jboolean JNICALL
Java_com_conime_ime_input_NativeCore_nativeIsPrefix(JNIEnv* env, jobject /*thiz*/,
                                                    jlong handle, jstring prefix) {
    NativeHandle* native = FromHandle(handle);
    if (native == nullptr || native->core == nullptr) return JNI_FALSE;
    return native->core->IsPrefix(ToUtf16(env, prefix)) ? JNI_TRUE : JNI_FALSE;
}

JNIEXPORT jstring JNICALL
Java_com_conime_ime_input_NativeCore_nativeToOutput(JNIEnv* env, jobject /*thiz*/,
                                                    jlong handle, jstring text,
                                                    jint direction) {
    NativeHandle* native = FromHandle(handle);
    if (native == nullptr || native->core == nullptr) return text;
    const std::u16string input = ToUtf16(env, text);
    std::u16string output;
    if (!native->core->ToOutput(input, int(direction), &output)) return text;
    return ToJavaString(env, output);
}

JNIEXPORT void JNICALL
Java_com_conime_ime_input_NativeCore_nativeSetLearned(JNIEnv* env, jobject /*thiz*/,
                                                      jlong handle, jstring key,
                                                      jstring chars) {
    NativeHandle* native = FromHandle(handle);
    if (native == nullptr || native->core == nullptr) return;
    native->core->SetLearned(ToUtf16(env, key), ToUtf16(env, chars));
}

JNIEXPORT void JNICALL
Java_com_conime_ime_input_NativeCore_nativeClearLearned(JNIEnv* /*env*/,
                                                        jobject /*thiz*/,
                                                        jlong handle) {
    NativeHandle* native = FromHandle(handle);
    if (native == nullptr || native->core == nullptr) return;
    native->core->ClearLearned();
}

JNIEXPORT void JNICALL
Java_com_conime_ime_input_NativeCore_nativeLearn(JNIEnv* env, jobject /*thiz*/,
                                                 jlong handle, jstring buffer,
                                                 jint code_point) {
    NativeHandle* native = FromHandle(handle);
    if (native == nullptr || native->core == nullptr) return;
    native->core->Learn(ToUtf16(env, buffer), uint32_t(code_point));
}

JNIEXPORT void JNICALL
Java_com_conime_ime_input_NativeCore_nativeSetLearningEnabled(JNIEnv* /*env*/,
                                                              jobject /*thiz*/,
                                                              jlong handle,
                                                              jboolean enabled) {
    NativeHandle* native = FromHandle(handle);
    if (native == nullptr || native->core == nullptr) return;
    native->core->SetLearningEnabled(enabled != JNI_FALSE);
}

JNIEXPORT jstring JNICALL
Java_com_conime_ime_input_NativeCore_nativeEnglish(JNIEnv* env, jobject /*thiz*/,
                                                   jlong handle, jstring prefix,
                                                   jint limit) {
    NativeHandle* native = FromHandle(handle);
    if (native == nullptr || native->core == nullptr) return env->NewStringUTF("");
    const char* raw = env->GetStringUTFChars(prefix, nullptr);
    if (raw == nullptr) return env->NewStringUTF("");
    std::string result = native->core->English(std::string(raw), int(limit));
    env->ReleaseStringUTFChars(prefix, raw);
    return env->NewStringUTF(result.c_str());
}

}  // extern "C"
