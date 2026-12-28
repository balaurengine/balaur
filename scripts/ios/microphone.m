// BalaurMicrophone.framework: the one call that asks an iPhone's owner for the
// microphone. App Store Connect reads an upload for it and refuses one with no
// NSMicrophoneUsageDescription (ITMS-90683), so it sits outside the runtime, and
// `balaur export` keeps it only for a game with `[voice] microphone_usage`.
// Built by scripts/package_runtime.sh, opened by crates/balaur_audio.

#import <AVFAudio/AVFAudio.h>

typedef void (*BalaurAnswer)(void *context, bool allowed);

/// Ask, and call `answer` once with `context`, from any thread.
__attribute__((visibility("default")))
void balaur_ask_microphone(BalaurAnswer answer, void *context) {
    void (^answered)(BOOL) = ^(BOOL allowed) {
        answer(context, allowed);
    };
    if (@available(iOS 17.0, *)) {
        [AVAudioApplication requestRecordPermissionWithCompletionHandler:answered];
    } else {
        [AVAudioSession.sharedInstance requestRecordPermission:answered];
    }
}
