package org.balaur.platform;

import android.app.ActivityManager;
import android.app.NativeActivity;
import android.content.Intent;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.Process;
import android.view.Window;

/**
 * The game's own activity: NativeActivity, declared {@code singleTop}, so a
 * notification's tap or a link into the game reaches the running game as a
 * new intent rather than a second activity under a live native library.
 *
 * NativeActivity drops a new intent; this makes it the activity's own, and an
 * activity always resumes after one, so a shim reads it as it resumes, the
 * way it reads the intent of a cold start.
 *
 * One game runs a process, under the first activity made in it
 * (ARCHITECTURE.md): a second one closes, never shown, and the process ends
 * with the game's own activity, so the next start is a whole game.
 *
 * An export with a launch screen starts the activity in a style with no
 * action bar, which the system draws before the game, and writes
 * {@code balaur_game}, the style the game runs in.
 *
 * It has no title bar whatever its theme says: the game draws the whole
 * window, and a bar under its picture would still push the content rect, the
 * safe area the game pads by, down by the bar's height.
 */
public class Game extends NativeActivity {
    /** The activity the game runs under: the first this process made. */
    private static Game game;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        if (game == null) {
            game = this;
        }
        int style = getResources().getIdentifier("balaur_game", "style", getPackageName());
        if (style != 0) {
            setTheme(style);
        }
        requestWindowFeature(Window.FEATURE_NO_TITLE);
        super.onCreate(savedInstanceState);
        if (this != game) {
            giveWay();
        }
    }

    /**
     * The native library closes the game's activity when its run is over, and
     * the process ends after what the game had posted to this thread: before
     * Android destroys the activity, so no start meets a game that ended.
     */
    @Override
    public void finish() {
        super.finish();
        if (this == game) {
            new Handler(Looper.getMainLooper()).post(Game::end);
        }
    }

    @Override
    protected void onDestroy() {
        if (this == game) {
            // NativeActivity's own waits on this thread for the game's to end.
            end();
        }
        super.onDestroy();
    }

    private static void end() {
        Process.killProcess(Process.myPid());
    }

    /**
     * A second activity closes over the game's, which takes its intent; from
     * another task, it brings the game's forward.
     */
    @SuppressWarnings("deprecation") // a task's id by another name needs API 29
    private void giveWay() {
        game.setIntent(getIntent());
        int task = game.getTaskId();
        if (task != getTaskId()) {
            try {
                for (ActivityManager.AppTask open : getSystemService(ActivityManager.class).getAppTasks()) {
                    if (open.getTaskInfo().persistentId == task) {
                        open.moveToFront();
                        break;
                    }
                }
            } catch (IllegalArgumentException closed) {
                // A task that closed as it was read: the game's is not it.
            }
        }
        finish();
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
    }
}
