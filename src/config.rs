//! Settings, read from `~/.ghostpane.conf`, or the file GHOSTPANE_CONFIG names.

use crate::tree::{Axis, Dir};
use std::path::PathBuf;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Split(Axis),
    Move(Dir),
    Focus(Dir),
    Resize(Dir),
    Dock,
    Release,
    ClosePane,
    Zoom,
    Show,
    Shortcuts,
    Arranger,
    /// To the next tab, or the previous one.
    Tab(bool),
}

/// Every bindable action: setting name, action, default keys, description.
#[rustfmt::skip]
pub const ACTIONS: &[(&str, Action, &str, &str)] = &[
    ("split-vertical",   Action::Split(Axis::Columns), "win+shift+<",          "Split the pane with a vertical divider"),
    ("split-horizontal", Action::Split(Axis::Rows),    "win+shift+-",          "Split the pane with a horizontal divider"),
    ("dock",             Action::Dock,                 "win+shift+enter",      "Dock the focused window into a pane"),
    ("release",          Action::Release,              "win+shift+backspace",  "Release the window from its pane"),
    ("close-pane",       Action::ClosePane,            "win+shift+x",          "Remove the pane (its window is released)"),
    ("zoom",             Action::Zoom,                 "win+shift+z",          "Zoom the window to full screen and back"),
    ("show-panes",       Action::Show,                 "win+shift+q",          "Show the panes and select an empty one"),
    ("shortcuts",        Action::Shortcuts,            "win+shift+h",          "Show this list of shortcuts"),
    ("arranger",         Action::Arranger,             "win+shift+g",          "Arrange many windows at once"),
    ("next-tab",         Action::Tab(true),            "win+shift+pagedown",   "Next window in this pane"),
    ("previous-tab",     Action::Tab(false),           "win+shift+pageup",     "Previous window in this pane"),
    ("move-left",        Action::Move(Dir::Left),      "win+shift+left",       "Move the window one pane left"),
    ("move-right",       Action::Move(Dir::Right),     "win+shift+right",      "Move the window one pane right"),
    ("move-up",          Action::Move(Dir::Up),        "win+shift+up",         "Move the window one pane up"),
    ("move-down",        Action::Move(Dir::Down),      "win+shift+down",       "Move the window one pane down"),
    ("focus-left",       Action::Focus(Dir::Left),     "win+alt+left",         "Go to the pane on the left"),
    ("focus-right",      Action::Focus(Dir::Right),    "win+alt+right",        "Go to the pane on the right"),
    ("focus-up",         Action::Focus(Dir::Up),       "win+alt+up",           "Go to the pane above"),
    ("focus-down",       Action::Focus(Dir::Down),     "win+alt+down",         "Go to the pane below"),
    ("resize-left",      Action::Resize(Dir::Left),    "win+ctrl+shift+left",  "Push the divider left"),
    ("resize-right",     Action::Resize(Dir::Right),   "win+ctrl+shift+right", "Push the divider right"),
    ("resize-up",        Action::Resize(Dir::Up),      "win+ctrl+shift+up",    "Push the divider up"),
    ("resize-down",      Action::Resize(Dir::Down),    "win+ctrl+shift+down",  "Push the divider down"),
];

const START_WITH_WINDOWS: &str = "start_with_windows";

pub const WIN: u8 = 1;
pub const SHIFT: u8 = 2;
pub const CTRL: u8 = 4;
pub const ALT: u8 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    pub mods: u8,
    pub vk: u16,
    /// Index into ACTIONS.
    pub action: usize,
}

pub struct Config {
    pub gap: i32,
    /// None when the file does not say; then the startup entry is left alone.
    pub start_with_windows: Option<bool>,
    /// Whether to look for new versions by itself.
    pub update_check: bool,
    pub bindings: Vec<Binding>,
    /// The keys in effect, as text, in ACTIONS order. Empty when unbound.
    pub keys: Vec<String>,
    pub errors: Vec<String>,
}

/// Finds the key that types `c` on the current layout. This is what makes `<` work
/// both on ISO keyboards (its own key) and on US ones (the comma key).
fn key_for_char(c: char) -> Option<u16> {
    let mut buf = [0u16; 2];
    let units = c.encode_utf16(&mut buf);
    if units.len() != 1 {
        return None;
    }
    let scan = unsafe { VkKeyScanW(units[0]) };
    (scan != -1).then_some(scan as u16 & 0xff)
}

fn parse_keys(text: &str, lookup: impl Fn(char) -> Option<u16>) -> Result<(u8, u16), String> {
    let text = text.to_lowercase();
    let mut parts: Vec<&str> = text.split('+').map(str::trim).collect();
    let key = parts.pop().unwrap_or("");
    let mut mods = 0;
    for m in parts {
        mods |= match m {
            "win" => WIN,
            "shift" => SHIFT,
            "ctrl" => CTRL,
            "alt" => ALT,
            _ => return Err(format!("unknown modifier '{m}'")),
        };
    }
    if mods & (WIN | CTRL | ALT) == 0 {
        return Err("needs win, ctrl or alt".into());
    }
    let vk = match key {
        "left" => VK_LEFT,
        "right" => VK_RIGHT,
        "up" => VK_UP,
        "down" => VK_DOWN,
        "enter" => VK_RETURN,
        "backspace" => VK_BACK,
        "space" => VK_SPACE,
        "tab" => VK_TAB,
        "escape" => VK_ESCAPE,
        "delete" => VK_DELETE,
        "insert" => VK_INSERT,
        "home" => VK_HOME,
        "end" => VK_END,
        "pageup" => VK_PRIOR,
        "pagedown" => VK_NEXT,
        "plus" => VK_OEM_PLUS,
        _ => {
            let mut chars = key.chars();
            let f_key = key.strip_prefix('f').and_then(|n| n.parse::<u16>().ok());
            match (chars.next(), chars.next(), f_key) {
                (_, _, Some(n @ 1..=24)) => VK_F1 + n - 1,
                (Some(c), None, _) => {
                    lookup(c).ok_or(format!("no key types '{c}' on this keyboard"))?
                }
                _ => return Err(format!("unknown key '{key}'")),
            }
        }
    };
    Ok((mods, vk))
}

fn parse(text: &str, lookup: impl Fn(char) -> Option<u16>) -> Config {
    let mut gap = 8;
    let mut start_with_windows = None;
    let mut update_check = true;
    let mut errors = Vec::new();
    let mut keys: Vec<String> = ACTIONS.iter().map(|a| a.2.to_string()).collect();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim_start_matches('\u{feff}').trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            errors.push(format!("line {}: expected name = value", n + 1));
            continue;
        };
        let (name, value) = (name.trim(), value.trim());
        if name == "gap" {
            match value.parse() {
                Ok(v @ 0..=100) => gap = v,
                _ => errors.push(format!("line {}: gap must be 0 to 100", n + 1)),
            }
        } else if name == START_WITH_WINDOWS || name == "update_check" {
            match value.to_lowercase().parse() {
                Ok(on) if name == START_WITH_WINDOWS => start_with_windows = Some(on),
                Ok(on) => update_check = on,
                Err(_) => errors.push(format!("line {}: {name} must be true or false", n + 1)),
            }
        } else if let Some(i) = ACTIONS.iter().position(|a| a.0 == name) {
            keys[i] = if value == "none" { String::new() } else { value.to_string() };
        } else {
            errors.push(format!("line {}: unknown setting '{name}'", n + 1));
        }
    }
    let mut bindings: Vec<Binding> = Vec::new();
    for (action, text) in keys.iter_mut().enumerate() {
        if text.is_empty() {
            continue;
        }
        let name = ACTIONS[action].0;
        match parse_keys(text, &lookup) {
            Ok((mods, vk)) => {
                if let Some(other) = bindings.iter().find(|b| b.mods == mods && b.vk == vk) {
                    errors.push(format!("{name}: same keys as {}", ACTIONS[other.action].0));
                    text.clear();
                } else {
                    bindings.push(Binding { mods, vk, action });
                }
            }
            Err(e) => {
                errors.push(format!("{name}: {e}"));
                text.clear();
            }
        }
    }
    Config { gap, start_with_windows, update_check, bindings, keys, errors }
}

impl Config {
    /// The modifiers of the first of these shortcuts that is on. 0 when all are off.
    fn modifiers(&self, actions: [Action; 2]) -> u8 {
        let of = |a| self.bindings.iter().find(|b| ACTIONS[b.action].1 == a).map(|b| b.mods);
        actions.into_iter().find_map(of).unwrap_or(0)
    }

    /// Holding these shows the tabs. Without any of their own, those of the split buttons.
    pub fn tab_modifiers(&self) -> u8 {
        match self.modifiers([Action::Tab(true), Action::Tab(false)]) {
            0 => self.split_modifiers(),
            own => own,
        }
    }

    /// Holding these keeps the panes showing, and with them the selection.
    pub fn select_modifiers(&self) -> u8 {
        self.modifiers([Action::Show, Action::ClosePane])
    }

    /// Holding these shows the split buttons.
    pub fn split_modifiers(&self) -> u8 {
        self.modifiers([Action::Split(Axis::Columns), Action::Split(Axis::Rows)])
    }
}

fn default_text() -> String {
    let mut s = String::from(
        "# Ghostpane settings. Choose \"Reload settings\" in the tray menu after editing.\n\
         #\n\
         # Keys: modifiers win, shift, ctrl, alt, then a character, f1-f24, or one of\n\
         # left right up down enter backspace space tab escape delete insert home end\n\
         # pageup pagedown plus. Use \"none\" to turn a shortcut off.\n\n\
         # Space around windows, in pixels.\n\
         gap = 8\n\n\
         # Start Ghostpane when you sign in to Windows: true or false.\n\
         start_with_windows = false\n\n\
         # Look for new versions on GitHub once a day: true or false. Ghostpane only\n\
         # tells you about them; it never installs one unasked.\n\
         update_check = true\n",
    );
    for (name, _, keys, help) in ACTIONS {
        s += &format!("\n# {help}\n{name} = {keys}\n");
    }
    s
}

/// Sets one option in the text of a settings file, keeping everything else.
fn with_option(text: &str, name: &str, value: &str) -> String {
    let is_it = |l: &&str| l.split_once('=').is_some_and(|(n, _)| n.trim() == name);
    let line = format!("{name} = {value}");
    // The last one counts when a name is repeated.
    if let Some(old) = text.lines().rfind(is_it) {
        let at = old.as_ptr() as usize - text.as_ptr() as usize;
        return format!("{}{line}{}", &text[..at], &text[at + old.len()..]);
    }
    let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let gap = if text.is_empty() || text.ends_with('\n') { "" } else { end };
    format!("{text}{gap}{line}{end}")
}

/// Writes start_with_windows to the settings file.
pub fn save_start_with_windows(on: bool) -> std::io::Result<()> {
    let path = path();
    let text = std::fs::read_to_string(&path)?;
    std::fs::write(&path, with_option(&text, START_WITH_WINDOWS, &on.to_string()))
}

pub fn path() -> PathBuf {
    if let Some(path) = std::env::var_os("GHOSTPANE_CONFIG") {
        return path.into();
    }
    PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join(".ghostpane.conf")
}

/// Loads the settings, writing a commented default file if there is none.
/// The flag says whether this was the first run.
pub fn load() -> (Config, bool) {
    let path = path();
    let first_run = !path.exists();
    let mut problem = None;
    let text = if first_run {
        if let Err(e) = std::fs::write(&path, default_text().replace('\n', "\r\n")) {
            problem = Some(format!("cannot write settings: {e}"));
        }
        String::new()
    } else {
        std::fs::read_to_string(&path).unwrap_or_else(|e| {
            problem = Some(format!("cannot read settings: {e}"));
            String::new()
        })
    };
    let mut config = parse(&text, key_for_char);
    config.errors.extend(problem);
    (config, first_run)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn iso(c: char) -> Option<u16> {
        match c {
            '<' => Some(VK_OEM_102),
            '-' => Some(VK_OEM_MINUS),
            'a'..='z' => Some(c.to_ascii_uppercase() as u16),
            _ => None,
        }
    }

    #[test]
    fn default_file_parses_cleanly() {
        let c = parse(&default_text(), iso);
        assert_eq!(c.errors, Vec::<String>::new());
        assert_eq!(c.bindings.len(), ACTIONS.len());
        assert_eq!(c.bindings[0], Binding { mods: WIN | SHIFT, vk: VK_OEM_102, action: 0 });
        assert_eq!(c.bindings[1].vk, VK_OEM_MINUS);
    }

    #[test]
    fn tabs_show_with_the_modifiers_in_the_settings() {
        assert_eq!(parse("", iso).tab_modifiers(), WIN | SHIFT);
        assert_eq!(parse("next-tab = ctrl+alt+n", iso).tab_modifiers(), CTRL | ALT);
        assert_eq!(parse("next-tab = none", iso).tab_modifiers(), WIN | SHIFT);
        assert_eq!(parse("next-tab = ctrl+alt+n", iso).split_modifiers(), WIN | SHIFT);
        assert_eq!(parse("split-vertical = ctrl+alt+n", iso).split_modifiers(), CTRL | ALT);
        assert_eq!(parse("next-tab = none\nprevious-tab = none", iso).tab_modifiers(), WIN | SHIFT);
        assert_eq!(parse("next-tab = f9", iso).tab_modifiers(), WIN | SHIFT);
    }

    #[test]
    fn overrides_and_errors() {
        let c = parse("gap=0\nzoom = ctrl+alt+f11\ndock = none\nrelease = shift+a\nwat = 1", iso);
        assert_eq!(c.gap, 0);
        assert!(c.bindings.iter().any(|b| b.mods == CTRL | ALT && b.vk == VK_F11));
        assert_eq!(c.bindings.len(), ACTIONS.len() - 2);
        assert_eq!(c.errors.len(), 2);
    }

    #[test]
    fn start_with_windows() {
        let read = |t| parse(t, iso).start_with_windows;
        assert_eq!(read("start_with_windows=true"), Some(true));
        assert_eq!(read("start_with_windows = False"), Some(false));
        assert_eq!(read("gap = 1"), None);
        assert_eq!(parse("start_with_windows = maybe", iso).errors.len(), 1);
        assert_eq!(read(&default_text()), Some(false));
        assert!(parse("", iso).update_check);
        assert!(!parse("update_check = false", iso).update_check);
    }

    #[test]
    fn setting_an_option_keeps_the_rest() {
        let set = |t| with_option(t, "x", "true");
        assert_eq!(set("# x = no\r\nx=false\r\ngap = 1\r\n"), "# x = no\r\nx = true\r\ngap = 1\r\n");
        assert_eq!(set("gap = 1\r\n"), "gap = 1\r\nx = true\r\n");
        assert_eq!(set("gap = 1"), "gap = 1\nx = true\n");
        assert_eq!(set(""), "x = true\n");
    }

    #[test]
    fn duplicates_are_reported() {
        let c = parse("dock = win+shift+x", iso);
        assert_eq!(c.errors.len(), 1);
    }
}
