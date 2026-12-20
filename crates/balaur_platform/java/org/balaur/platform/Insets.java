package org.balaur.platform;

import android.app.Activity;
import android.os.Build;
import android.view.View;
import android.view.WindowInsets;

/**
 * Hears the window's safe area and the keyboard move, which winit drops
 * ({@code ContentRectChanged}), so the engine asks for them only when they
 * did rather than every frame.
 *
 * From Android 15 a window lies under the system's bars, and NativeActivity's
 * content rect is the whole of it, so there the sizes come from here
 * ({@link #covered}).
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
        if (underBars()) {
            // The view's own answer comes frames later, through the UI thread.
            heard(game.getWindowManager().getCurrentWindowMetrics().getWindowInsets());
        }
        game.runOnUiThread(() -> {
            View decor = game.getWindow().getDecorView();
            decor.setOnApplyWindowInsetsListener((view, insets) -> {
                heard(insets);
                return view.onApplyWindowInsets(insets);
            });
            // NativeActivity measures its content rect on layout, which is
            // where the keyboard shrinking the window shows below Android 11.
            decor.getViewTreeObserver().addOnGlobalLayoutListener(() -> heard(decor.getRootWindowInsets()));
            decor.requestApplyInsets();
        });
    }

    /** Whether the system lays the window under its bars: Android 15 on. */
    private static boolean underBars() {
        return Build.VERSION.SDK_INT >= Build.VERSION_CODES.VANILLA_ICE_CREAM;
    }

    private static void heard(WindowInsets insets) {
        if (underBars() && insets != null) {
            android.graphics.Insets bars =
                    insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
            int keyboard = insets.getInsets(WindowInsets.Type.ime()).bottom;
            covered(bars.left, bars.top, bars.right, bars.bottom, Math.max(0, keyboard - bars.bottom));
        }
        moved();
    }
}
