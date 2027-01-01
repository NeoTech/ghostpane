# Ghostpane

tmux-style panes for the windows on your Windows 11 desktop. Split the screen, lock
programs into the panes, and shuffle them around from the keyboard. It lives in the
tray as a small ghost.

Ghostpane only moves and resizes windows from outside. When you exit, every program
keeps running and every window stays exactly where it is.

![Four panes, each filled by a window](docs/panes.png)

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
| Win+Shift+arrows | Move the window to the next pane, swapping with what is there; left and right go on to the next desktop |
| Win+Alt+arrows | Go to the next pane, empty ones included |
| Win+Ctrl+Shift+arrows | Push the divider |
| Win+Shift+Enter | Dock the focused window |
| Win+Shift+Backspace | Release the window to where it was before |
| Win+Shift+X | Remove the pane and release its windows |
| Win+Shift+Z | Zoom the window to the whole screen, and back |
| Win+Shift+Q | Show the panes and select an empty one; again for the next |
| Win+Shift+G | Arrange many windows at once |
| Win+Shift+PageUp / PageDown | Switch between the windows in a pane |
| Win+Shift+H | Show all shortcuts |
| Ctrl+drag a window | Drop it into a pane |

- Splitting while a floating window has the focus docks that window too, so
  Win+Shift+< is all it takes to start.
- Dropping a docked window on another swaps the two. Dropping a floating window on a
  full pane adds it there as a tab.
- Docked windows are locked: dragged without Ctrl, they snap back. Dragging their
  border moves the divider.
- Closing a program leaves its pane empty. To remove it, press Win+Shift+Q until it is
  highlighted, then Win+Shift+X. The selection lasts while you hold Win+Shift, and a few
  seconds after.

These replace a few Windows shortcuts while Ghostpane runs, such as Win+Shift+arrows
(move to another monitor) and Win+Alt+up/down (snap to top/bottom).

Win+Shift+H lists them all, with any changes you made:

![The shortcut list](docs/shortcuts.png)

## Several windows in one pane

Windows that share a pane lie on top of each other. Hold Win+Shift with the mouse anywhere
in the pane to see their tabs at the bottom, and click one to bring it to the front. The
others are only covered, never hidden or minimized. Let go of the keys and the tabs are
gone; the mouse alone never brings them up.

If you change the `next-tab` shortcut in the settings, hold the modifier keys of that one
instead.

![Tabs at the bottom of a pane](docs/tabs.png)

## Splitting and removing with the mouse

Hold Win+Shift for a moment and every pane shows buttons in its middle: split it side by
side, split it top and bottom, or remove it. Removing a pane never closes its windows; they
go back to where they were. The buttons stay while you hold the keys, so you can click
several in a row to set up a screen. Any other key hides them.

![Buttons on three panes](docs/split.png)

If you change the `split-vertical` shortcut in the settings, hold its modifier keys instead.

## Arranging many windows

Win+Shift+G, or *Arrange windows* in the tray menu, opens the arranger. Drag over the
squares to size a grid, or pick one of the layouts, and choose:

- **This desktop** arranges the windows of this desktop. If there are more windows than
  panes, the extra ones become tabs.
- **Spread out** gives every window a pane of its own. The ones that don't fit go to new
  desktops with the same layout, added at the end.
- **Collect all** brings the windows of every desktop here. The emptied desktops stay.

![The arranger](docs/arranger.png)

The new layout replaces the panes that were there. Minimized and fixed-size windows and
programs running as administrator are left alone. With several monitors, each one gets
the layout, and only *Spread out* moves windows from one monitor to another.

## Virtual desktops

Every virtual desktop has its own panes, much like the windows in tmux. Switch as
usual with Win+Ctrl+left/right or Task View (Win+Tab).

Win+Shift+right in the rightmost pane takes the window along to the next desktop, and
Win+Shift+left in the leftmost one to the previous. With several monitors, the next
monitor comes first. The window lands in an empty pane, or stays undocked if there is
none. Past the last desktop nothing happens.

Windows has no official way to move other programs' windows between desktops, so for
this, *Spread out* and *Collect all*, Ghostpane uses an interface meant for Explorer. If a Windows update changes it, Ghostpane says so and leaves the windows
where they are; everything else keeps working.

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
    ghostctl arrange --pattern 3x2                # or spread, or collect
    ghostctl list                                 # panes and what is in them
    ghostctl help

## Updates

Ghostpane looks for a new release on GitHub shortly after it starts and then once a
day, and tells you when there is one. Nothing is downloaded until you choose *Update* in
the tray menu or run `ghostctl update`. The installer runs only if its SHA-256 matches
the one published with the release, and Ghostpane then restarts with the same panes. Set `update_check = false` to turn the daily check off.

A copy you built yourself does not replace itself; it opens the releases page instead.

## After a crash

If Ghostpane crashes or is killed, start it again: your panes come back, with the windows
that are still open in them. For this it keeps the current panes in
`%LOCALAPPDATA%\Ghostpane\layout.json`, and removes that file when it closes normally.

`crash.log` in the same folder tells when Ghostpane started and closed, and for a crash
where in the program it happened and the last steps before it. Please add it when you
[report a crash](https://github.com/NeoTech/ghostpane/issues). Neither file contains
window titles or anything you type. A start with no `closed` or `CRASHED` after it means
that something else ended Ghostpane.

## Limits

- Programs running as administrator can't be moved, and shortcuts don't work while one
  has the focus, unless Ghostpane runs as administrator too.
- Programs with a minimum size can stick out of a small pane.
- The panes are not kept when you close Ghostpane, only after a crash or an update.

## Releases

Every push to `main` builds and packages Ghostpane on GitHub and runs all the tests below,
with real windows, keys and mouse. To publish a version, set it in `Cargo.toml` and push a
matching tag, such as `v0.1.0`. It is released only if every test passes.

The `.pdb` file with each release turns the addresses in a crash log into lines of source.

## Tests

    cargo test                                              # geometry and settings
    powershell -ExecutionPolicy Bypass -File tests\cli.ps1    # panes, through ghostctl
    powershell -ExecutionPolicy Bypass -File tests\smoke.ps1  # real keys and mouse: hands off
    powershell -ExecutionPolicy Bypass -File tests\desktops.ps1 # virtual desktops: hands off
    powershell -ExecutionPolicy Bypass -File tests\arrange.ps1 # tabs and the arranger: hands off
    powershell -ExecutionPolicy Bypass -File tests\update.ps1 # updates, from a fake GitHub
    powershell -ExecutionPolicy Bypass -File tests\crash.ps1 # the crash log and what comes back
    powershell -ExecutionPolicy Bypass -File tests\stress.ps1 # fast random switching: hands off

## License

Apache License 2.0, see [LICENSE](LICENSE).
