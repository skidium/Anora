// Discord status through the official Social SDK. No account is linked: the SDK
// hands the activity to the Discord app installed on the phone.
#define DISCORDPP_IMPLEMENTATION
#include <discordpp.h>

#include <android/log.h>
#include <jni.h>

#include <optional>
#include <string>

namespace {
// Only ever touched from DiscordRPC's one thread.
std::optional<discordpp::Client> client;
// What Discord last said: "ok", or why the card isn't up.
std::string said;
// Whether Discord has answered the last card; the log no longer matters then.
bool answered = false;

// UTF-8 bytes rather than jstring, whose own encoding breaks emoji.
std::optional<std::string> text(JNIEnv* env, jobjectArray fields, jsize index) {
    auto bytes = static_cast<jbyteArray>(env->GetObjectArrayElement(fields, index));
    if (bytes == nullptr) return std::nullopt;
    std::string out(env->GetArrayLength(bytes), '\0');
    env->GetByteArrayRegion(bytes, 0, out.size(), reinterpret_cast<jbyte*>(out.data()));
    env->DeleteLocalRef(bytes);
    return out;
}
}  // namespace

extern "C" {

JNIEXPORT void JNICALL Java_com_anora_music_data_discord_DiscordRPC_nativeUpdate(
    JNIEnv* env, jobject, jlong appId, jint type, jboolean leadWithSong, jlong start, jlong end,
    jobjectArray fields) {
    if (!client) {
        client.emplace();
        client->AddLogCallback(
            [](const std::string& message, discordpp::LoggingSeverity) {
                __android_log_print(ANDROID_LOG_WARN, "Anora", "Discord: %s", message.c_str());
                if (!answered) said = message;
            },
            discordpp::LoggingSeverity::Warning);
        client->SetApplicationId(static_cast<uint64_t>(appId));
    }
    discordpp::Activity activity;
    // Left out, Discord's Android app says "Listening to Game".
    activity.SetName("Anora");
    activity.SetType(static_cast<discordpp::ActivityTypes>(type));
    activity.SetStatusDisplayType(leadWithSong ? discordpp::StatusDisplayTypes::Details
                                               : discordpp::StatusDisplayTypes::State);
    activity.SetDetails(text(env, fields, 0));
    activity.SetState(text(env, fields, 1));
    activity.SetDetailsUrl(text(env, fields, 2));

    discordpp::ActivityAssets assets;
    assets.SetLargeImage(text(env, fields, 3));
    assets.SetLargeText(text(env, fields, 4));
    activity.SetAssets(assets);

    discordpp::ActivityTimestamps times;
    times.SetStart(static_cast<uint64_t>(start));
    if (end > 0) times.SetEnd(static_cast<uint64_t>(end));
    activity.SetTimestamps(times);

    for (jsize i = 5; i + 1 < env->GetArrayLength(fields); i += 2) {
        discordpp::ActivityButton button;
        button.SetLabel(text(env, fields, i).value_or(""));
        button.SetUrl(text(env, fields, i + 1).value_or(""));
        activity.AddButton(button);
    }
    answered = false;
    client->UpdateRichPresence(activity, [](const discordpp::ClientResult& result) {
        __android_log_print(result.Successful() ? ANDROID_LOG_DEBUG : ANDROID_LOG_WARN, "Anora",
                            "Discord status: %s",
                            result.Successful() ? "shown" : result.Error().c_str());
        answered = true;
        said = result.Successful() ? "ok" : result.Error();
    });
}

JNIEXPORT void JNICALL Java_com_anora_music_data_discord_DiscordRPC_nativeClear(JNIEnv*, jobject) {
    if (client) client->ClearRichPresence();
}

JNIEXPORT jbyteArray JNICALL Java_com_anora_music_data_discord_DiscordRPC_nativePump(JNIEnv* env, jobject) {
    discordpp::RunCallbacks();
    if (said.empty()) return nullptr;
    jbyteArray out = env->NewByteArray(said.size());
    env->SetByteArrayRegion(out, 0, said.size(), reinterpret_cast<const jbyte*>(said.data()));
    said.clear();
    return out;
}

JNIEXPORT void JNICALL Java_com_anora_music_data_discord_DiscordRPC_nativeClose(JNIEnv*, jobject) {
    client.reset();
}
}
