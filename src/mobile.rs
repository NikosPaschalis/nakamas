use crate::{signal::Result, transport::Link};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use tokio::sync::mpsc;

pub struct Mobile {
    pub link: Link,
    pub events: mpsc::Receiver<serde_json::Value>,
    child: Child,
}
impl Mobile {
    pub fn start(link: Link, sdp: String, name: &str, alternate: bool) -> Result<Self> {
        Self::spawn(
            link,
            serde_json::json!({"alternate":alternate,"name":name,"sdp":{"type":"offer","sdp":sdp}}),
        )
    }
    pub fn join(link: Link, url: &str, name: &str) -> Result<Self> {
        Self::spawn(link, serde_json::json!({"name":name,"join":url}))
    }
    fn spawn(link: Link, initial: serde_json::Value) -> Result<Self> {
        let error = "Could not start NakamasMobile.exe. Extract both files together.";
        let path = std::env::current_exe()
            .map_err(|_| error)?
            .with_file_name("NakamasMobile.exe");
        let mut command = Command::new(path);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|_| error)?;
        let stdout = child.stdout.take().ok_or(error)?;
        let (tx, events) = mpsc::channel(5);
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(|line| line.ok()) {
                let Ok(event) = serde_json::from_str(&line) else {
                    break;
                };
                if tx.blocking_send(event).is_err() {
                    break;
                }
            }
        });
        let mut mobile = Self {
            link,
            events,
            child,
        };

        writeln!(mobile.child.stdin.as_mut().ok_or(error)?, "{initial}").map_err(|_| error)?;
        Ok(mobile)
    }
    pub async fn answer(&mut self, offer: &str) -> Result<()> {
        let sdp = self.link.answer(offer).await?;
        let encoded = serde_json::to_string(&sdp).map_err(|_| "Cannot encode answer")?;
        writeln!(
            self.child.stdin.as_mut().ok_or("Helper unavailable")?,
            "{encoded}"
        )
        .map_err(|_| "Invite closed")
    }
    pub fn approve(&mut self) -> Result<()> {
        self.child
            .stdin
            .as_mut()
            .ok_or("Helper unavailable")?
            .write_all(b"approve\n")
            .map_err(|_| "Invite closed")
    }
    pub fn finish(mut self) -> Link {
        self.child.stdin.take();
        self.link
    }
}
