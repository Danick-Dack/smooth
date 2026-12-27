//! Which processes are commands somebody typed into a terminal and may be waiting for.

/// How long a command has to take before its end is news, in seconds.
pub const LONG: i64 = 30;

#[derive(Clone, Debug, PartialEq)]
pub struct Process {
    pub pid: u32,
    pub parent: u32,
    /// `cargo.exe`
    pub name: String,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    pub pid: u32,
    pub shell: u32,
    /// The process whose window it runs in.
    pub terminal: u32,
    pub name: String,
}

const SHELLS: [&str; 6] = ["powershell", "pwsh", "cmd", "bash", "zsh", "nu"];
const TERMINALS: [&str; 12] = ["windowsterminal", "openconsole", "conhost", "mintty", "wezterm-gui", "alacritty", "tabby", "hyper", "warp", "code", "cursor", "zed"];

fn stem(path: &str) -> String {
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path).to_ascii_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).to_string()
}
/// Does this program show a terminal? A plain console window belongs to the shell in it.
pub fn is_terminal(exe: &str) -> bool {
    let s = stem(exe);
    TERMINALS.contains(&s.as_str()) || SHELLS.contains(&s.as_str())
}

/// Shells that other programs start for their own work do not count, only those in a terminal.
pub fn typed(all: &[Process]) -> Vec<Command> {
    let by = |pid: u32| all.iter().find(|p| p.pid == pid);
    let mut out = vec![];
    for p in all {
        let name = stem(&p.name);
        if SHELLS.contains(&name.as_str()) || matches!(name.as_str(), "conhost" | "openconsole") {
            continue;
        }
        let Some(shell) = by(p.parent).filter(|s| SHELLS.contains(&stem(&s.name).as_str())) else { continue };
        let Some(above) = by(shell.parent) else { continue };
        let terminal = match stem(&above.name) {
            // Started from Start. Its window belongs to the terminal Windows is set to, or to the shell itself.
            s if s == "explorer" => all.iter().find(|p| stem(&p.name) == "windowsterminal").map_or(shell.pid, |t| t.pid),
            s if TERMINALS.contains(&s.as_str()) => above.pid,
            _ => continue,
        };
        out.push(Command { pid: p.pid, shell: shell.pid, terminal, name });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_what_was_typed() {
        let p = |pid, parent, name: &str| Process { pid, parent, name: name.into() };
        let mut all = vec![
            p(1, 0, "explorer.exe"),
            p(2, 1, "WindowsTerminal.exe"),
            p(3, 2, "pwsh.exe"),
            p(4, 3, "cargo.exe"),
            p(5, 4, "rustc.exe"),
            p(6, 3, "conhost.exe"),
            // A program that uses a shell for itself.
            p(7, 1, "claude.exe"),
            p(8, 7, "bash.exe"),
            p(9, 8, "node.exe"),
            p(10, 1, "cmd.exe"),
            p(11, 10, "ping.exe"),
        ];
        assert_eq!(typed(&all), [Command { pid: 4, shell: 3, terminal: 2, name: "cargo".into() }, Command { pid: 11, shell: 10, terminal: 2, name: "ping".into() }]);
        all.remove(1);
        assert_eq!(typed(&all).iter().map(|c| (c.pid, c.terminal)).collect::<Vec<_>>(), [(11, 10)]);
        assert!(is_terminal(r"C:\x\WindowsTerminal.exe") && is_terminal("cmd.exe") && !is_terminal("explorer.exe"));
    }
}
