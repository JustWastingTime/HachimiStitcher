//! A capture session: frames go to a worker thread that collects and stitches them.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};

use crate::stitch::{encode_png, Collector, Frame, PushResult};

/// Frames kept in memory at most (each is width*height*4 bytes).
pub const MAX_FRAMES: usize = 120;
/// Tallest image produced.
pub const MAX_HEIGHT: usize = 60_000;

enum Msg {
    Frame(Frame),
    Finish,
}

#[derive(Default)]
pub struct Status {
    /// Frames queued but not yet processed.
    pub in_flight: AtomicUsize,
    /// Consecutive processed frames that showed no movement.
    pub still_streak: AtomicUsize,
    pub kept: AtomicUsize,
    pub gaps: AtomicUsize,
    /// Worker wants capture to stop (limit reached, error).
    pub stop_requested: AtomicBool,
    pub finished: AtomicBool,
    /// Messages for the user, drained by the render thread.
    pub messages: Mutex<Vec<String>>,
}

impl Status {
    fn say(&self, msg: impl Into<String>) {
        self.messages.lock().unwrap().push(msg.into());
    }
}

/// Hook run after a screenshot is saved: (image, saved PNG path) -> Ok(note) or Err(reason).
pub type AfterSave = Box<dyn Fn(&Frame, &Path) -> Result<String, String> + Send>;

/// Hook run on the stitched image before it is saved: may change the image,
/// and returns a note for the user (empty for none).
pub type BeforeSave = Box<dyn Fn(&mut Frame) -> String + Send>;

pub struct Session {
    tx: Option<SyncSender<Msg>>,
    pub status: Arc<Status>,
}

impl Session {
    /// `before_save` runs on the worker on the stitched image (e.g. add the
    /// effective SP header). `after_save` runs after the PNG is written (e.g.
    /// copy to clipboard); its error, if any, is reported to the user.
    pub fn start(
        out_dir: PathBuf,
        file_stem: String,
        before_save: Option<BeforeSave>,
        after_save: Option<AfterSave>,
    ) -> Self {
        let (tx, rx) = sync_channel::<Msg>(2);
        let status = Arc::new(Status::default());
        let st = status.clone();
        std::thread::Builder::new()
            .name("longshot-worker".into())
            .spawn(move || {
                let mut collector = Collector::new(MAX_FRAMES);
                let mut stopped = false;
                loop {
                    match rx.recv() {
                        Ok(Msg::Frame(frame)) => {
                            if !stopped {
                                match collector.push(frame) {
                                    PushResult::Started => {}
                                    PushResult::Still => {
                                        st.still_streak.fetch_add(1, Ordering::SeqCst);
                                    }
                                    PushResult::Moved => st.still_streak.store(0, Ordering::SeqCst),
                                    PushResult::Gap => {
                                        st.still_streak.store(0, Ordering::SeqCst);
                                        if st.gaps.fetch_add(1, Ordering::SeqCst) == 0 {
                                            st.say("Scrolled too fast, part of the page may be missing. Scroll slower.");
                                        }
                                    }
                                    PushResult::Rejected(why) => {
                                        st.say(why);
                                        stopped = true;
                                        st.stop_requested.store(true, Ordering::SeqCst);
                                    }
                                }
                                if !stopped && collector.reached_trailing_section() {
                                    // Inspiration tab: everything after "Inspiration History" is left out anyway.
                                    st.say("Reached Inspiration History, stopping there.");
                                    stopped = true;
                                    st.stop_requested.store(true, Ordering::SeqCst);
                                }
                                st.kept.store(collector.kept_count(), Ordering::SeqCst);
                            }
                            st.in_flight.fetch_sub(1, Ordering::SeqCst);
                        }
                        Ok(Msg::Finish) => {
                            st.say("Stitching...");
                            finish(collector, &out_dir, &file_stem, &st, before_save.as_ref(), after_save.as_ref());
                            break;
                        }
                        // Sender dropped without Finish: cancelled.
                        Err(_) => break,
                    }
                }
                st.finished.store(true, Ordering::SeqCst);
            })
            .expect("spawn longshot worker");
        Self { tx: Some(tx), status }
    }

    /// Queue a frame. Returns false (and drops it) if the worker is busy.
    pub fn try_push(&self, frame: Frame) -> bool {
        let Some(tx) = &self.tx else { return false };
        self.status.in_flight.fetch_add(1, Ordering::SeqCst);
        match tx.try_send(Msg::Frame(frame)) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => {
                self.status.in_flight.fetch_sub(1, Ordering::SeqCst);
                false
            }
        }
    }

    /// Stop capturing and stitch in the background.
    pub fn finish(&mut self) {
        if let Some(tx) = self.tx.take() {
            // Blocking send is fine: the queue holds at most two frames.
            let _ = tx.send(Msg::Finish);
        }
    }

    /// Stop capturing and throw everything away.
    pub fn cancel(&mut self) {
        self.tx = None;
    }
}

fn finish(
    collector: Collector,
    out_dir: &PathBuf,
    stem: &str,
    st: &Status,
    before_save: Option<&BeforeSave>,
    after_save: Option<&AfterSave>,
) {
    let Some(mut result) = collector.finish(MAX_HEIGHT) else {
        st.say("No frames were captured, so nothing was saved.");
        return;
    };
    let note = before_save.map(|hook| hook(&mut result.image)).unwrap_or_default();
    if let Err(e) = std::fs::create_dir_all(out_dir) {
        st.say(format!("Could not create {}: {e}", out_dir.display()));
        return;
    }
    let path = out_dir.join(format!("{stem}.png"));
    match encode_png(&result.image, &path) {
        Ok(()) => {
            let mut msg = if !result.scrolled {
                format!("The list didn't scroll, so a normal screenshot was saved to {}", path.display())
            } else {
                format!(
                "Saved long screenshot ({}x{}) to {}",
                result.image.width,
                result.image.height,
                path.display()
                )
            };
            if result.truncated {
                msg.push_str(&format!(" (cut at {MAX_HEIGHT} px)"));
            }
            msg.push_str(&note);
            if let Some(hook) = after_save {
                match hook(&result.image, &path) {
                    Ok(note) => msg.push_str(&note),
                    Err(e) => msg.push_str(&format!(" Couldn't copy it to the clipboard: {e}.")),
                }
            }
            st.say(msg);
        }
        Err(e) => st.say(format!("Failed to save PNG: {e}")),
    }
}
