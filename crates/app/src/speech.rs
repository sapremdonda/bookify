//! Read aloud using the system's own voices.
//!
//! On Windows this talks to the built-in speech engine (SAPI, the same voices as
//! Narrator) directly, on its own thread: no helper processes, extra DLLs or
//! downloads. Elsewhere it uses `espeak-ng` / `espeak` when installed. One call speaks
//! one page; the app turns the page and starts the next when it finishes.

pub struct Speaker {
    engine: Engine,
    /// Page being spoken now.
    pub page: Option<u32>,
    /// −5 (slow) … +5 (fast).
    pub rate: i32,
}

impl Speaker {
    pub fn new(rate: i32) -> Self {
        Self {
            engine: Engine::default(),
            page: None,
            rate: rate.clamp(-5, 5),
        }
    }

    pub fn is_available() -> bool {
        Engine::is_available()
    }

    /// Start speaking `text` (stops anything already playing).
    pub fn speak(&mut self, page: u32, text: &str) -> Result<(), String> {
        self.engine.speak(text, self.rate)?;
        self.page = Some(page);
        Ok(())
    }

    /// Whether a page is being spoken right now.
    pub fn is_speaking(&mut self) -> bool {
        self.engine.is_speaking()
    }

    pub fn stop(&mut self) {
        self.engine.stop();
        self.page = None;
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        self.stop();
    }
}

// ------------------------------------------------------------------ Windows: SAPI

#[cfg(windows)]
mod sapi {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
    use std::sync::Arc;
    use std::time::Duration;

    use windows::core::PCWSTR;
    use windows::Win32::Media::Speech::{
        ISpVoice, SpVoice, SPF_ASYNC, SPF_IS_NOT_XML, SPF_PURGEBEFORESPEAK, SPRS_DONE,
        SPVOICESTATUS,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
    };

    enum Cmd {
        Speak { text: String, rate: i32 },
        Stop,
    }

    /// The speech engine runs on its own thread (COM is set up there, never on the UI
    /// thread). `speaking` is cleared by that thread when a page has been read out.
    #[derive(Default)]
    pub struct Engine {
        tx: Option<Sender<Cmd>>,
        speaking: Arc<AtomicBool>,
    }

    impl Engine {
        pub fn is_available() -> bool {
            true
        }

        fn sender(&mut self) -> Result<&Sender<Cmd>, String> {
            if self.tx.is_none() {
                let (tx, rx) = mpsc::channel();
                let speaking = self.speaking.clone();
                std::thread::Builder::new()
                    .name("speech".into())
                    .spawn(move || run(rx, speaking))
                    .map_err(|e| format!("could not start the speech engine: {e}"))?;
                self.tx = Some(tx);
            }
            Ok(self.tx.as_ref().expect("just set"))
        }

        pub fn speak(&mut self, text: &str, rate: i32) -> Result<(), String> {
            // Mark as speaking now, so the app doesn't see "finished" before the
            // engine thread has even started.
            self.speaking.store(true, Ordering::Release);
            let text = text.to_owned();
            self.sender()?
                .send(Cmd::Speak { text, rate })
                .map_err(|_| "the speech engine stopped".to_owned())
        }

        pub fn is_speaking(&mut self) -> bool {
            self.speaking.load(Ordering::Acquire)
        }

        pub fn stop(&mut self) {
            self.speaking.store(false, Ordering::Release);
            if let Some(tx) = &self.tx {
                let _ = tx.send(Cmd::Stop);
            }
        }
    }

    fn run(rx: Receiver<Cmd>, speaking: Arc<AtomicBool>) {
        // SAFETY: plain COM calls on this thread's own apartment; the voice object never
        // leaves this thread.
        unsafe {
            if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                log::warn!("speech: COM could not start");
                speaking.store(false, Ordering::Release);
                return;
            }
            let voice: ISpVoice = match CoCreateInstance(&SpVoice, None, CLSCTX_ALL) {
                Ok(v) => v,
                Err(e) => {
                    log::warn!("speech: no voice available ({e})");
                    speaking.store(false, Ordering::Release);
                    CoUninitialize();
                    return;
                }
            };
            let mut stream = 0u32;
            loop {
                match rx.recv_timeout(Duration::from_millis(120)) {
                    Ok(Cmd::Speak { text, rate }) => {
                        // SAPI rate is −10..10; ours is −5..5.
                        let _ = voice.SetRate(rate.clamp(-5, 5) * 2);
                        let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
                        let flags = (SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0 | SPF_IS_NOT_XML.0) as u32;
                        if let Err(e) = voice.Speak(PCWSTR(wide.as_ptr()), flags, Some(&mut stream)) {
                            log::warn!("speech: {e}");
                            speaking.store(false, Ordering::Release);
                        }
                    }
                    Ok(Cmd::Stop) => {
                        let empty = [0u16];
                        let flags = (SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0) as u32;
                        let _ = voice.Speak(PCWSTR(empty.as_ptr()), flags, None);
                    }
                    Err(RecvTimeoutError::Timeout) => {
                        if speaking.load(Ordering::Acquire) {
                            let mut status = SPVOICESTATUS::default();
                            let done = voice
                                .GetStatus(&mut status, std::ptr::null_mut())
                                .is_ok()
                                && status.ulLastStreamQueued == stream
                                && status.dwRunningState == SPRS_DONE.0 as u32;
                            if done {
                                speaking.store(false, Ordering::Release);
                            }
                        }
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
            drop(voice);
            CoUninitialize();
        }
    }
}

#[cfg(windows)]
use sapi::Engine;

// ------------------------------------------------------------------ elsewhere: espeak

#[cfg(not(windows))]
mod espeak {
    use std::io::Write;
    use std::process::{Child, Command, Stdio};

    #[derive(Default)]
    pub struct Engine {
        child: Option<Child>,
    }

    impl Engine {
        pub fn is_available() -> bool {
            which("espeak-ng").is_some() || which("espeak").is_some()
        }

        pub fn speak(&mut self, text: &str, rate: i32) -> Result<(), String> {
            self.stop();
            let exe = which("espeak-ng")
                .or_else(|| which("espeak"))
                .ok_or("no speech engine found (install espeak-ng)")?;
            let mut child = Command::new(exe)
                .args(["-s", &(170 + rate * 20).to_string()])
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
            Ok(())
        }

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
        }
    }

    fn which(name: &str) -> Option<std::path::PathBuf> {
        let path = std::env::var_os("PATH")?;
        std::env::split_paths(&path)
            .map(|d| d.join(name))
            .find(|p| p.is_file())
    }
}

#[cfg(not(windows))]
use espeak::Engine;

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
