package org.balaur.platform;

import android.Manifest;
import android.app.Activity;
import android.content.pm.PackageManager;

/**
 * The question for the microphone, asked as {@code microphone.start} first runs.
 * {@code balaur_platform} calls {@link #request} from the game's thread and
 * registers {@link #answered}.
 */
public final class Microphone {
    /** The question's request: one microphone, one question at a time. */
    private static final long ONE = 0;

    private Microphone() {}

    /** Whether the game may record. Registered by balaur_platform. */
    static native void answered(boolean allowed);

    /** Ask, or answer at once where the person already said yes. */
    public static void request(final Activity game) {
        game.runOnUiThread(() -> {
            if (game.checkSelfPermission(Manifest.permission.RECORD_AUDIO)
                    == PackageManager.PERMISSION_GRANTED) {
                answered(true);
            } else if (!Permission.ask(game, Manifest.permission.RECORD_AUDIO, ONE)) {
                answered(false);
            }
        });
    }
}
