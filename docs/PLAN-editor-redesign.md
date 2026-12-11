# Plan: the editor shell's look

What is left of the shell's craft pass, against the screen catalogue in
[EDITOR-SCREENS.md](EDITOR-SCREENS.md).

## Steps

1. **Golden screens.** `scripts/uiaudit.sh` captures every screen but checks
   none. Commit a half-resolution set under `docs/screens/` and fail on a pixel
   delta over a threshold. Done when a change that moves a panel fails the
   check until the set is updated.
