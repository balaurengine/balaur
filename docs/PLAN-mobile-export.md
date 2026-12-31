# Exporting for mobile

What is left before an iOS or Android export is a game a player can hold.
`balaur export --target ios` and `--target android` are built, and
`scripts/export_check.sh` checks the bundles on every build. An app sent to
the background runs no fixed step and holds its sounds until it comes back
(`App::run_fixed_steps`, `AudioState::set_away`).

## Steps

1. **A frame and a touch on a real phone.** CI stops at "a device would
   install this" and checks the shaders as GLSL ES 3.10
   (`crates/balaur_render/src/shader_checks.rs`). The Android emulator's GLES
   backend draws an exported game. `touch_button`, `touch_stick`, the gestures
   and the keyboard height are tested headless; the iPhone 13 mini runs
   exported builds through `xcrun devicectl`, with no recorded touch check.
   Done: an exported game draws, plays sound and answers touch on one
   iPhone and one Android phone, and a CI job launches the export on the
   iOS simulator and an Android emulator on every push. The Android run
   also reads a screen with TalkBack and follows the system's font scale,
   both built (the AccessKit fork, `balaur_platform::font_scale`) and never
   run on a phone.
2. **What a phone lends a game.** The `device` module
   (`crates/balaur_platform/src/device.rs`) holds the motor, the share sheet,
   the photo picker (`pick_photo`, with `image.encode` to shrink it) and the
   review prompt; `secrets.*` keeps a token in the Keychain or behind an
   Android Keystore key. `window::set_keep_awake` holds the display on
   through iOS's idle timer and Android's `FLAG_KEEP_SCREEN_ON`, and
   `window::set_status_bar` and `set_status_bar_hidden` set the bar's icons
   for the page under it and hide it. The picker and the secrets are tested
   through stand-ins and the file store only; the display and the bar are
   only compiled. Still to add behind it: the camera,
   geolocation and biometrics, `navigator.share` on a page, and an exact
   iPhone buzz through Core Haptics. Done: a game on a phone reads its
   position, picks a photo and keeps a secret across a restart, and a page
   shares a file.
3. **An iOS build App Store Connect takes.** The export's `Info.plist`
   names `CFBundleSupportedPlatforms`, `UIDeviceFamily` from `[apple]
   devices`, `arm64` in `UIRequiredDeviceCapabilities` on a device, and every
   orientation or `UIRequiresFullScreen` on an iPad. It keeps the `DT*` keys
   and `BuildMachineOSBuild` that `scripts/package_runtime.sh` writes into
   the template from the SDK and the Xcode it built with. The bundle, its
   executable and its folder in the `.ipa` are named for `[application]
   name`, and a device bundle missing a key fails the export, naming it
   (`crates/balaur_export/src/apple/store.rs`). The native scripts
   framework carries the keys of the Xcode that built it, and a device's is
   built with Xcode alone. A signature against a provisioning profile names
   the app as the profile does: its identifier, its team, `get-task-allow`
   and `beta-reports-active`, read back with `codesign -d` and refused where
   they differ. The SDK is whichever Xcode the `macos-latest` runner has
   selected when `build-platforms` builds the templates. From April 2027 App
   Store Connect takes only builds made with the iOS 27 SDK, so that runner
   needs Xcode 27 selected by then. Done: an `.ipa` App Store Connect
   accepts, installed from TestFlight.
4. **Every device a game runs on.** An Android export declares
   `android.hardware.touchscreen` and `android.hardware.faketouch` optional
   unless `[android] features` names touch, and a held orientation's screen
   optional, so Play offers it to Chromebooks and devices with a mouse
   alone. The game's activity handles a fold, a resize and a keyboard
   without being started again. `minSdkVersion` is 26, where AAudio
   (cpal's Android backend) and notification channels begin. An iOS build
   runs on iPhone and iPad by default, and either is offered on Apple
   silicon Macs and Vision Pro. Still to add: Android TV, which takes a
   `LEANBACK_LAUNCHER` category, a banner and D-pad play. Done: one export
   installed from Play on a phone, a Chromebook without touch and a tablet.
5. **Full frame rate on phones.** Polyglot Pirates 2.0.1 draws at 8 to 14
   frames a second on an old Android phone, whose vitals report `gpu_ms` 0
   at 360x760, likely the GLES backend. On an iPhone a tap is not answered
   at once, and the run sends none of its event rows. Since then 2D views
   draw faster, OpenGL draws on old Android phones, and compiled pipelines are
   kept between launches; none is measured on either phone. Done: the same build
   holds the display's rate on that phone and an iPhone, with the frame's
   cost and the backend read from the game's vitals.
