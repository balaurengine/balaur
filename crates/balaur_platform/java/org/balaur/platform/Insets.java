package org.balaur.platform;

import android.app.Activity;
import android.os.Build;
import android.view.DisplayCutout;
import android.view.View;
import android.view.WindowInsets;

/**
 * Hears the window's safe area and the keyboard move, which winit drops
 * ({@code ContentRectChanged}), so the engine asks for them only when they
 * did rather than every frame.
 *
 * The sizes come from here too ({@link #covered}): NativeActivity's content
 * rect is one figure for the bars and the keyboard alike, not measured until
 * the first layout, and from Android 15 the whole window.
 *
 * {@code balaur_render} asks for this once through {@code balaur_platform},
 * which registers the natives; the listeners run on the UI thread.
 */
public final class Insets {
    private Insets() {}

    /** The safe area or the keyboard may have moved. Registered by balaur_platform. */
    static native void moved();

    /**
     * What covers the window from each side, in its pixels: the bars and the
     * display's cutout, and the keyboard above the bottom one. Said before
     * {@link #moved}. Registered by balaur_platform.
     */
    static native void covered(int left, int top, int right, int bottom, int keyboard);

    /**
     * Listen on the window's decor view: its insets, and each layout pass.
     * Called on the game's thread, before its first frame is laid out.
     */
    public static void listen(final Activity game) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            // The view's own answer comes frames later, through the UI thread.
            heard(game.getWindowManager().getCurrentWindowMetrics().getWindowInsets());
        }
        game.runOnUiThread(() -> {
            View decor = game.getWindow().getDecorView();
            decor.setOnApplyWindowInsetsListener((view, insets) -> {
                heard(insets);
                return view.onApplyWindowInsets(insets);
            });
            // The keyboard shrinking the window shows on layout below Android 11.
            decor.getViewTreeObserver().addOnGlobalLayoutListener(() -> heard(decor.getRootWindowInsets()));
            decor.requestApplyInsets();
        });
    }

    private static void heard(WindowInsets insets) {
        if (insets != null) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                android.graphics.Insets bars =
                        insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
                int keyboard = insets.getInsets(WindowInsets.Type.ime()).bottom;
                covered(bars.left, bars.top, bars.right, bars.bottom, Math.max(0, keyboard - bars.bottom));
            } else {
                legacy(insets);
            }
        }
        moved();
    }

    // Android 8 to 10 (API 26 to 29) count the keyboard into the bottom one,
    // and say apart how tall the bar there is with none up.
    @SuppressWarnings("deprecation")
    private static void legacy(WindowInsets insets) {
        int left = insets.getSystemWindowInsetLeft();
        int top = insets.getSystemWindowInsetTop();
        int right = insets.getSystemWindowInsetRight();
        int bottom = insets.getSystemWindowInsetBottom();
        int bar = Math.min(bottom, insets.getStableInsetBottom());
        int keyboard = bottom - bar;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P && insets.getDisplayCutout() != null) {
            DisplayCutout cutout = insets.getDisplayCutout();
            left = Math.max(left, cutout.getSafeInsetLeft());
            top = Math.max(top, cutout.getSafeInsetTop());
            right = Math.max(right, cutout.getSafeInsetRight());
            bar = Math.max(bar, cutout.getSafeInsetBottom());
        }
        covered(left, top, right, bar, keyboard);
    }
}
