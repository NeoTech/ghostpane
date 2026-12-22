# Ghostpane

tmux-style panes for the windows on your Windows 11 desktop. Split the screen, lock
programs into the panes, and shuffle them around from the keyboard. It lives in the
tray as a small ghost.

Ghostpane only moves and resizes windows from outside. When you exit, every program
keeps running and every window stays exactly where it is.

## Install

Download the installer from the [releases page](https://github.com/NeoTech/ghostpane/releases).
It installs for your user only and needs no administrator rights. It is not
code-signed, so Windows SmartScreen may ask you to confirm the first time.

## Build and run

Needs Rust with the MSVC toolchain.

    cargo build --release
    target\release\ghostpane.exe

It always runs in the background: the terminal is free at once and can be closed.
`ghostctl quit` or the tray menu stops it.

The two programs, `ghostpane.exe` (the tray app) and `ghostctl.exe` (the command
line), need nothing else installed.

## Shortcuts

| Keys | Does |
| --- | --- |
| Win+Shift+< | Split with a vertical divider |
| Win+Shift+- | Split with a horizontal divider |
| Win+Shift+arrows | Move the window to the next pane, swapping with what is there |
| Win+Alt+arrows | Go to the next pane, empty ones included |
| Win+Ctrl+Shift+arrows | Push the divider |
| Win+Shift+Enter | Dock the focused window |
| Win+Shift+Backspace | Release the window to where it was before |
| Win+Shift+X | Remove the pane and release its window |
| Win+Shift+Z | Zoom the window to the whole screen, and back |
| Win+Shift+Q | Show the panes for a moment |
| Win+Shift+H | Show all shortcuts |
| Ctrl+drag a window | Drop it into a pane |

- Splitting while a floating window has the focus docks that window too, so
  Win+Shift+< is all it takes to start.
- Dropping a docked window on another swaps the two. Dropping a floating window on a
  docked one replaces it, and the old one goes back to where it was before docking.
- Docked windows are locked: dragged without Ctrl, they snap back. Dragging their
  border moves the divider.
- Closing a program leaves its pane empty.

These replace a few Windows shortcuts while Ghostpane runs, such as Win+Shift+arrows
(move to another monitor) and Win+Alt+up/down (snap to top/bottom).

## Settings

Right-click the ghost and choose *Edit settings*, then *Reload settings*. The file is
`%USERPROFILE%\.ghostpane.conf`, and every shortcut and the gap between windows can be
changed there. `start_with_windows = true` starts Ghostpane when you sign in, `false`
removes it from startup again; both take effect on reload. `<` means whichever key types `<` on your keyboard: the one next to the
left Shift on European layouts, the comma key on US ones.

## Command line

`ghostctl` runs the same commands on a running Ghostpane:

    ghostctl windows                              # what can be docked
    ghostctl split-vertical --window firefox      # by title, or by 0x handle
    ghostctl dock --window spotify --pane 2
    ghostctl list                                 # panes and what is in them
    ghostctl help

## Limits

- Programs running as administrator can't be moved, and shortcuts don't work while one
  has the focus, unless Ghostpane runs as administrator too.
- Programs with a minimum size can stick out of a small pane.
- There is one set of panes per monitor, shared by all virtual desktops.
- The layout is not saved between runs.

## Releases

The *Release* workflow builds, tests and packages the installer. To publish a version,
set it in `Cargo.toml` and push a matching tag, such as `v0.1.0`. Running the workflow
by hand builds the installer without publishing it.

## Tests

    cargo test                                              # geometry and settings
    powershell -ExecutionPolicy Bypass -File tests\cli.ps1    # panes, through ghostctl
    powershell -ExecutionPolicy Bypass -File tests\smoke.ps1  # real keys and mouse: hands off

## License

Apache License 2.0, see [LICENSE](LICENSE).
