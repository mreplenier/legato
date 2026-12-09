//! The palette's search in the code (`runCodeSearch`, `codeNotice` of
//! app.js): asked of the server's index of the whole instance, and asked
//! again every 1.2 s while that index fills, since the answer grows. The
//! last answer stays on screen while the next is asked, where the page went
//! back to « Reading the code… » at every ask.

use crate::i18n::tr;
use eframe::egui;

use super::Task;
use crate::dss::codesearch::CodeResult;
use crate::ui::Server;

/// The pause between two asks while the index fills, and how many asks
/// before giving up on an index that stopped growing (`MAX_CODE_POLLS`).
const POLL_S: f64 = 1.2;
const MAX_POLLS: u32 = 60;

#[derive(Default)]
pub(crate) struct CodeSearch {
    /// The instance and query asked about, and what came back for them.
    asked: Option<(String, String)>,
    task: Option<Task<Result<CodeResult, String>>>,
    got: Option<Result<CodeResult, String>>,
    polls: u32,
    next_at: Option<f64>,
}

impl CodeSearch {
    /// Asks for `q` on `instance` unless that is what was asked, and again
    /// once it is time to. Answers what the palette says instead of rows:
    /// the reading, the error, or how far the index has got.
    pub fn ask(&mut self, server: &Server, ctx: &egui::Context, instance: &str, q: &str) -> Option<String> {
        let now = ctx.input(|i| i.time);
        if self.asked.as_ref().is_none_or(|(i, a)| i != instance || a != q) {
            *self = CodeSearch { asked: Some((instance.into(), q.into())), ..Default::default() };
            self.spawn(server, ctx);
        }
        if let Some(got) = self.task.as_mut().and_then(|t| t.ready()) {
            let got = std::mem::replace(got, Err(String::new()));
            self.task = None;
            // A freshly installed index says 0 of 0 until it is told what to
            // read: not finished growing, so asked again all the same.
            if got.as_ref().is_ok_and(|r| !r.progress.done) && self.polls < MAX_POLLS {
                self.next_at = Some(now + POLL_S);
            }
            self.got = Some(got);
        }
        if let Some(at) = self.next_at {
            if now >= at {
                self.next_at = None;
                self.polls += 1;
                self.spawn(server, ctx);
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(at - now));
            }
        }
        match &self.got {
            None => Some(tr("Reading the instance's code…", "Lecture du code de l'instance…").into()),
            Some(Err(e)) => Some(e.clone()),
            Some(Ok(r)) => {
                let p = r.progress;
                if p.done || (p.total > 0 && p.read >= p.total) {
                    None
                } else if p.total == 0 {
                    Some(tr("Reading the instance's code…", "Lecture du code de l'instance…").into())
                } else {
                    Some(tr(format!("Indexing: {} of {} scripts read…", p.read, p.total), format!("Indexation en cours : {} scripts sur {} lus…", p.read, p.total)))
                }
            }
        }
    }

    /// The last answer, if it was one.
    pub fn result(&self) -> Option<&CodeResult> {
        self.got.as_ref().and_then(|g| g.as_ref().ok())
    }

    fn spawn(&mut self, server: &Server, ctx: &egui::Context) {
        let Some((instance, q)) = self.asked.clone() else { return };
        let s = server.clone();
        self.task = Some(Task::spawn(ctx, async move {
            let client = s.client(&instance).map_err(|e| format!("{e:#}"))?;
            s.code_search(&client, &q, false).await.map_err(|e| format!("{e:#}"))
        }));
    }
}
