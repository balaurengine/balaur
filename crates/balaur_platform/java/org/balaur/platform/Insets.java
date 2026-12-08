package org.balaur.platform;

import android.app.Activity;
import android.view.View;

/**
 * Hears the window's safe area and the keyboard move, which winit drops
 * ({@code ContentRectChanged}), so the engine asks for them only when they
 * did rather than every frame.
 *
 * {@code balaur_render} asks for this once through {@code balaur_platform},
 * which registers {@link #moved}; the listeners run on the UI thread.
 */
public final class Insets {
    private Insets() {}

    /** The safe area or the keyboard may have moved. Registered by balaur_platform. */
    static native void moved();

    /** Listen on the window's decor view: its insets, and each layout pass. */
    public static void listen(final Activity game) {
        game.runOnUiThread(() -> {
            View decor = game.getWindow().getDecorView();
            decor.setOnApplyWindowInsetsListener((view, insets) -> {
                moved();
                return view.onApplyWindowInsets(insets);
            });
            // NativeActivity measures its content rect on layout, which is
            // where the keyboard shrinking the window shows below Android 11.
            decor.getViewTreeObserver().addOnGlobalLayoutListener(Insets::moved);
            decor.requestApplyInsets();
        });
    }
}
