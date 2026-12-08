package org.balaur.platform;

import android.app.Activity;
import android.os.Build;
import android.view.View;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowInsetsController;

/**
 * The status and navigation bars over the game: their icons drawn for a
 * light page or a dark one, and the status bar hidden or shown.
 *
 * {@code balaur_render} calls this from the game's thread through
 * {@code balaur_platform}; a window's bars are only touched on the UI thread.
 */
public final class SystemBars {
    private static final int INSETS_CONTROLLER_API = 30;

    private SystemBars() {}

    /** Dark icons over a light page when {@code lightPage}, light ones otherwise. */
    public static void set(final Activity game, final boolean lightPage, final boolean hidden) {
        game.runOnUiThread(() -> apply(game.getWindow(), lightPage, hidden));
    }

    private static void apply(Window window, boolean lightPage, boolean hidden) {
        if (Build.VERSION.SDK_INT >= INSETS_CONTROLLER_API) {
            WindowInsetsController bars = window.getInsetsController();
            if (bars == null) {
                return;
            }
            int light = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                    | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
            bars.setSystemBarsAppearance(lightPage ? light : 0, light);
            if (hidden) {
                bars.setSystemBarsBehavior(WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
                bars.hide(WindowInsets.Type.statusBars());
            } else {
                bars.show(WindowInsets.Type.statusBars());
            }
            return;
        }
        legacy(window.getDecorView(), lightPage, hidden);
    }

    // Android 8 to 10 (API 26 to 29) have only the view's flags.
    @SuppressWarnings("deprecation")
    private static void legacy(View decor, boolean lightPage, boolean hidden) {
        int light = View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR | View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR;
        int flags = decor.getSystemUiVisibility() & ~(light | View.SYSTEM_UI_FLAG_FULLSCREEN);
        if (lightPage) {
            flags |= light;
        }
        if (hidden) {
            flags |= View.SYSTEM_UI_FLAG_FULLSCREEN;
        }
        decor.setSystemUiVisibility(flags);
    }
}
