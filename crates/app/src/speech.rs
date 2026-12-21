//! Read aloud using the system's own voices.
//!
//! On Windows this drives the built-in speech synthesiser (System.Speech, the same
//! voices as Narrator) through a hidden PowerShell process: no extra DLLs or
//! downloads. Elsewhere it uses `espeak-ng` / `espeak` when installed. One process
//! speaks one page; the app turns the page and starts the next when it finishes.

use std::io::Write;
use std::process::{Child, Command, Stdio};

pub struct Speaker {
    child: Option<Child>,
    /// Page being spoken now.
    pub page: Option<u32>,
    /// −5 (slow) … +5 (fast).
    pub rate: i32,
}

impl Speaker {
    pub fn new(rate: i32) -> Self {
        Self {
            child: None,
            page: None,
            rate: rate.clamp(-5, 5),
        }
    }

    pub fn is_available() -> bool {
        cfg!(windows) || which("espeak-ng").is_some() || which("espeak").is_some()
    }

    /// Start speaking `text` (stops anything already playing).
    pub fn speak(&mut self, page: u32, text: &str) -> Result<(), String> {
        self.stop();
        let mut cmd = command(self.rate)?;
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("could not start the speech engine: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            // Written on a thread so a long page never blocks the UI on a full pipe.
            let text = text.to_owned();
            std::thread::spawn(move || {
                let _ = stdin.write_all(text.as_bytes());
            });
        }
        self.child = Some(child);
        self.page = Some(page);
        Ok(())
    }

    /// Whether a page is being spoken right now.
    pub fn is_speaking(&mut self) -> bool {
        match &mut self.child {
            Some(c) => match c.try_wait() {
                Ok(None) => true,
                _ => {
                    self.child = None;
                    false
                }
            },
            None => false,
        }
    }

    pub fn stop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        self.page = None;
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(windows)]
fn command(rate: i32) -> Result<Command, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // System.Speech rate is −10..10; ours is −5..5.
    let script = format!(
        "[Console]::InputEncoding = [Text.Encoding]::UTF8; \
         Add-Type -AssemblyName System.Speech; \
         $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; \
         $s.Rate = {}; \
         $s.Speak([Console]::In.ReadToEnd())",
        rate * 2
    );
    let mut cmd = Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        &script,
    ])
    .creation_flags(CREATE_NO_WINDOW);
    Ok(cmd)
}

#[cfg(not(windows))]
fn command(rate: i32) -> Result<Command, String> {
    let exe = which("espeak-ng")
        .or_else(|| which("espeak"))
        .ok_or("no speech engine found (install espeak-ng)")?;
    let mut cmd = Command::new(exe);
    cmd.args(["-s", &(170 + rate * 20).to_string()]);
    Ok(cmd)
}

fn which(name: &str) -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

/// Text of a page tidied for speaking: hyphenated line breaks joined, runs of
/// whitespace collapsed.
pub fn speakable(text: &str) -> String {
    let joined = text.replace("-\r\n", "").replace("-\n", "");
    joined.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speakable_joins_hyphenation_and_whitespace() {
        assert_eq!(
            speakable("an exam-\nple\n of  text\r\n"),
            "an example of text"
        );
    }
}
