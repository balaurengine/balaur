package org.balaur.platform;

import android.app.Activity;
import android.content.Context;
import android.text.InputType;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.autofill.AutofillValue;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;

/**
 * The keyboard a field being typed into asks for: a one-pixel view that
 * adopts an {@link InputConnection}, which NativeActivity has none of.
 *
 * <p>Through it the keyboard composes (Chinese, Japanese, Korean, and the
 * word Gboard underlines as it is typed), deletes, labels its Return key,
 * and the system fills in an account, a password or a code from a message.
 * What it hears goes to the game as {@link #typed}, which {@code
 * balaur_platform} registers; the game's thread calls {@link #show} and
 * {@link #hide}, and the view is only touched on the UI thread.
 *
 * <p>The input and Return key are named by the words a scene writes:
 * {@code email}, {@code password}, {@code done}, {@code search}.
 */
public final class TextInput {
    /** Text typed with nothing being composed. */
    static final int TEXT = 0;
    /** Text that settles what was being composed. */
    static final int COMMIT = 1;
    /** What is being composed so far, shown in place. */
    static final int COMPOSE = 2;
    static final int BACKSPACE = 3;
    static final int DELETE = 4;
    static final int ENTER = 5;

    private static Field field;

    private TextInput() {}

    /** What the keyboard did; registered by balaur_platform. */
    static native void typed(int what, String text);

    /** Raise the keyboard for {@code input}, its Return key labelled {@code enter}. */
    public static void show(final Activity game, final String input, final String enter,
            final boolean multiline) {
        game.runOnUiThread(() -> {
            if (field == null) {
                field = new Field(game);
                game.addContentView(field, new ViewGroup.LayoutParams(1, 1));
            }
            InputMethodManager keyboard =
                    (InputMethodManager) game.getSystemService(Context.INPUT_METHOD_SERVICE);
            boolean changed = field.dress(input, enter, multiline);
            field.requestFocus();
            // Each ask starts over: the field's caret may have moved, and a
            // composition of the old place is dropped.
            if (changed || field.composing) {
                field.composing = false;
                keyboard.restartInput(field);
            }
            keyboard.showSoftInput(field, InputMethodManager.SHOW_IMPLICIT);
        });
    }

    /** Put the keyboard away. */
    public static void hide(final Activity game) {
        game.runOnUiThread(() -> {
            if (field == null) {
                return;
            }
            InputMethodManager keyboard =
                    (InputMethodManager) game.getSystemService(Context.INPUT_METHOD_SERVICE);
            keyboard.hideSoftInputFromWindow(field.getWindowToken(), 0);
            field.composing = false;
            field.clearFocus();
        });
    }

    /** The view the keyboard types into; it draws nothing. */
    static final class Field extends View {
        private String input = "text";
        private String enter = "enter";
        private boolean multiline;
        boolean composing;

        Field(Context context) {
            super(context);
            setFocusable(true);
            setFocusableInTouchMode(true);
            setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_YES);
        }

        /** Wear these hints; whether any changed. */
        boolean dress(String input, String enter, boolean multiline) {
            boolean changed = !input.equals(this.input) || !enter.equals(this.enter)
                    || multiline != this.multiline;
            this.input = input;
            this.enter = enter;
            this.multiline = multiline;
            String hint = autofillHint(input);
            if (hint == null) {
                setAutofillHints((String[]) null);
            } else {
                setAutofillHints(hint);
            }
            return changed;
        }

        @Override
        public boolean onCheckIsTextEditor() {
            return true;
        }

        @Override
        public InputConnection onCreateInputConnection(EditorInfo info) {
            info.inputType = inputType(input, multiline);
            info.imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI | EditorInfo.IME_FLAG_NO_FULLSCREEN
                    | action(enter, multiline);
            info.initialSelStart = 0;
            info.initialSelEnd = 0;
            return new Connection(this);
        }

        @Override
        public int getAutofillType() {
            return View.AUTOFILL_TYPE_TEXT;
        }

        @Override
        public AutofillValue getAutofillValue() {
            return AutofillValue.forText("");
        }

        /** What the system filled in, typed. */
        @Override
        public void autofill(AutofillValue value) {
            if (value != null && value.isText()) {
                typed(TEXT, value.getTextValue().toString());
            }
        }
    }

    /** What the keyboard says, told to the game rather than kept. */
    static final class Connection extends BaseInputConnection {
        private final Field field;

        Connection(Field field) {
            super(field, false);
            this.field = field;
        }

        @Override
        public boolean commitText(CharSequence text, int newCursorPosition) {
            typed(field.composing ? COMMIT : TEXT, text.toString());
            field.composing = false;
            return true;
        }

        @Override
        public boolean setComposingText(CharSequence text, int newCursorPosition) {
            field.composing = text.length() > 0;
            typed(COMPOSE, text.toString());
            return true;
        }

        @Override
        public boolean setComposingRegion(int start, int end) {
            return true;
        }

        @Override
        public boolean finishComposingText() {
            if (field.composing) {
                field.composing = false;
                typed(COMMIT, null);
            }
            return true;
        }

        @Override
        public boolean deleteSurroundingText(int before, int after) {
            for (int i = 0; i < before; i++) {
                typed(BACKSPACE, null);
            }
            for (int i = 0; i < after; i++) {
                typed(DELETE, null);
            }
            return true;
        }

        @Override
        public boolean deleteSurroundingTextInCodePoints(int before, int after) {
            return deleteSurroundingText(before, after);
        }

        @Override
        public boolean performEditorAction(int action) {
            typed(ENTER, null);
            return true;
        }

        /** Keys a keyboard sends rather than text: delete, Return, a digit. */
        @Override
        public boolean sendKeyEvent(KeyEvent event) {
            if (event.getAction() != KeyEvent.ACTION_DOWN) {
                return true;
            }
            switch (event.getKeyCode()) {
                case KeyEvent.KEYCODE_DEL:
                    typed(BACKSPACE, null);
                    break;
                case KeyEvent.KEYCODE_FORWARD_DEL:
                    typed(DELETE, null);
                    break;
                case KeyEvent.KEYCODE_ENTER:
                case KeyEvent.KEYCODE_NUMPAD_ENTER:
                    typed(ENTER, null);
                    break;
                default:
                    int c = event.getUnicodeChar();
                    if (c != 0) {
                        typed(TEXT, new String(Character.toChars(c)));
                    }
            }
            return true;
        }
    }

    static int inputType(String input, boolean multiline) {
        int text = InputType.TYPE_CLASS_TEXT;
        int type;
        switch (input) {
            case "email":
                type = text | InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS;
                break;
            case "number":
                type = InputType.TYPE_CLASS_NUMBER | InputType.TYPE_NUMBER_FLAG_SIGNED
                        | InputType.TYPE_NUMBER_FLAG_DECIMAL;
                break;
            case "phone":
                type = InputType.TYPE_CLASS_PHONE;
                break;
            case "url":
                type = text | InputType.TYPE_TEXT_VARIATION_URI;
                break;
            case "password":
            case "new_password":
                type = text | InputType.TYPE_TEXT_VARIATION_PASSWORD;
                break;
            case "code":
                type = InputType.TYPE_CLASS_NUMBER;
                break;
            default:
                type = text | InputType.TYPE_TEXT_FLAG_AUTO_CORRECT
                        | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES;
        }
        if (multiline && (type & InputType.TYPE_MASK_CLASS) == InputType.TYPE_CLASS_TEXT) {
            type |= InputType.TYPE_TEXT_FLAG_MULTI_LINE;
        }
        return type;
    }

    static int action(String enter, boolean multiline) {
        switch (enter) {
            case "done":
                return EditorInfo.IME_ACTION_DONE;
            case "go":
                return EditorInfo.IME_ACTION_GO;
            case "next":
                return EditorInfo.IME_ACTION_NEXT;
            case "search":
                return EditorInfo.IME_ACTION_SEARCH;
            case "send":
                return EditorInfo.IME_ACTION_SEND;
            default:
                return multiline ? EditorInfo.IME_FLAG_NO_ENTER_ACTION
                        : EditorInfo.IME_ACTION_UNSPECIFIED;
        }
    }

    /** What the system may fill in, as the autofill framework names it. */
    static String autofillHint(String input) {
        switch (input) {
            case "email":
                return View.AUTOFILL_HINT_EMAIL_ADDRESS;
            case "phone":
                return View.AUTOFILL_HINT_PHONE;
            case "password":
                return View.AUTOFILL_HINT_PASSWORD;
            case "new_password":
                return "newPassword";
            case "code":
                return "smsOTPCode";
            default:
                return null;
        }
    }
}
