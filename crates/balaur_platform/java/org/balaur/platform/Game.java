package org.balaur.platform;

import android.app.ActivityManager;
import android.app.NativeActivity;
import android.content.Intent;
import android.os.Build;
import android.os.Bundle;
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
 * One game runs a process, under the first activity made in it: the native
 * library boots once (crates/balaur_android). {@code singleTop} keeps a start
 * from making a second activity only while the game is the top of its task;
 * started over a sign-in page or the share sheet with another intent than the
 * task began with, or into another task, Android makes one. That one hands
 * the game its intent, brings the game's task forward and closes, never
 * shown. And the game ends with its activity: when the game quits, which
 * closes it, or Android destroys it (a configuration change the manifest does
 * not take, a stopped activity reclaimed), the process ends there, so the
 * next start is a new process and a whole game, not a second one under a
 * library that ran.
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
        boolean second = game != null;
        if (!second) {
            game = this;
        }
        int style = getResources().getIdentifier("balaur_game", "style", getPackageName());
        if (style != 0) {
            setTheme(style);
        }
        requestWindowFeature(Window.FEATURE_NO_TITLE);
        super.onCreate(savedInstanceState);
        if (second) {
            giveWay();
            return;
        }
    }

    /** The native library closes the activity when the game's run is over. */
    @Override
    public void finish() {
        super.finish();
        if (this == game) {
            Process.killProcess(Process.myPid());
        }
    }

    @Override
    protected void onDestroy() {
        if (this != game) {
            super.onDestroy();
            return;
        }
        // NativeActivity's own would wait here, on the main thread, for a
        // game that does not end with its activity.
        Process.killProcess(Process.myPid());
    }

    /**
     * A second activity closes over the game's, which takes its intent. Made
     * in another task than the game's, it brings that one forward where a
     * task says which it is, from Android 10.
     */
    private void giveWay() {
        game.setIntent(getIntent());
        int task = game.getTaskId();
        if (task != getTaskId() && Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            for (ActivityManager.AppTask open : getSystemService(ActivityManager.class).getAppTasks()) {
                if (open.getTaskInfo().taskId == task) {
                    open.moveToFront();
                }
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
