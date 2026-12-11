package org.balaur.platform;

import android.app.NativeActivity;
import android.content.Intent;
import android.os.Bundle;

/**
 * The game's own activity: NativeActivity, declared {@code singleTop}, so a
 * notification's tap or a link into the game reaches the running game as a
 * new intent rather than a second activity under a live native library.
 *
 * NativeActivity drops a new intent; this makes it the activity's own, and an
 * activity always resumes after one, so a shim reads it as it resumes, the
 * way it reads the intent of a cold start.
 *
 * An export with a launch screen starts the activity in a style with no
 * action bar, which the system draws before the game, and writes
 * {@code balaur_game}, the style the game runs in.
 */
public class Game extends NativeActivity {
    @Override
    protected void onCreate(Bundle savedInstanceState) {
        int style = getResources().getIdentifier("balaur_game", "style", getPackageName());
        if (style != 0) {
            setTheme(style);
        }
        super.onCreate(savedInstanceState);
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
    }
}
