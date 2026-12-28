// BalaurMicrophone.framework: the one call that asks an iPhone's owner for the
// microphone. App Store Connect reads an upload for it and refuses one with no
// NSMicrophoneUsageDescription (ITMS-90683), so it sits outside the runtime, and
// `balaur export` keeps it only for a game with `[microphone] usage`.
// Built by scripts/package_runtime.sh, opened by crates/balaur_audio.

#import <AVFAudio/AVFAudio.h>

typedef void (*BalaurAnswer)(void *context, bool allowed);

/// Whether the app may record, asking nobody: 1 yes, -1 no, 0 never asked.
__attribute__((visibility("default")))
int balaur_microphone_permission(void) {
    if (@available(iOS 17.0, *)) {
        switch (AVAudioApplication.sharedInstance.recordPermission) {
            case AVAudioApplicationRecordPermissionGranted: return 1;
            case AVAudioApplicationRecordPermissionDenied: return -1;
            default: return 0;
        }
    }
    switch (AVAudioSession.sharedInstance.recordPermission) {
        case AVAudioSessionRecordPermissionGranted: return 1;
        case AVAudioSessionRecordPermissionDenied: return -1;
        default: return 0;
    }
}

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
