package org.balaur.platform;

import android.Manifest;
import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.os.Bundle;

/**
 * The system's prompt for one permission, from an unseen activity:
 * NativeActivity forwards no permission result, so this asks and answers
 * {@link Microphone} for RECORD_AUDIO and {@link Notifications} for
 * POST_NOTIFICATIONS (Android 13 and later).
 */
public final class Permission extends Activity {
    private static final String NAME = "org.balaur.platform.permission";
    private static final int ASKED = 1;

    private boolean answered;

    /** Ask for {@code permission}; false when the game's manifest has no such activity. */
    static boolean ask(Activity game, String permission, long request) {
        try {
            game.startActivity(new Intent(game, Permission.class)
                    .putExtra(NAME, permission)
                    .putExtra(Notifications.REQUEST, request));
            return true;
        } catch (ActivityNotFoundException e) {
            return false;
        }
    }

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        // Recreated under the prompt (a rotation): it is already up.
        if (saved == null) {
            requestPermissions(new String[] {permission()}, ASKED);
        }
    }

    @Override
    public void onRequestPermissionsResult(int code, String[] permissions, int[] results) {
        super.onRequestPermissionsResult(code, permissions, results);
        answer(results.length > 0 && results[0] == PackageManager.PERMISSION_GRANTED);
        finish();
    }

    @Override
    protected void onDestroy() {
        super.onDestroy();
        // Cleared by a tap bringing the game forward, with no result.
        if (isFinishing() && !answered) {
            answer(checkSelfPermission(permission()) == PackageManager.PERMISSION_GRANTED);
        }
    }

    private String permission() {
        return getIntent().getStringExtra(NAME);
    }

    private void answer(boolean granted) {
        answered = true;
        if (Manifest.permission.RECORD_AUDIO.equals(permission())) {
            Microphone.answered(granted);
        } else {
            Notifications.allowed(getIntent().getLongExtra(Notifications.REQUEST, -1), granted);
        }
    }
}
