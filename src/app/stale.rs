//! Whether the flow on screen is still the project's: the point
//! of the project's feed it was read at, then what others did since, asked
//! when the window comes back to the front and every two minutes while it
//! stays there. The dock offers the reload once there is something.

use crate::i18n::tr;
use eframe::egui;

use super::Task;
use crate::ui::Server;
use crate::ui::changes::StaleResponse;

/// `EVERY`: how often the feed is asked while the window has the focus.
const EVERY_S: f64 = 120.0;

#[derive(Default)]
pub(crate) struct Stale {
    /// The newest point of the feed when the flow was read; 0 until it is
    /// known, and then nothing is compared.
    since: i64,
    base: Option<Task<Result<StaleResponse, String>>>,
    check: Option<Task<Result<StaleResponse, String>>>,
    next_at: f64,
    focused: bool,
    /// The last answer: what the pill says, and the lines under it.
    pub answer: Option<StaleResponse>,
}

impl Stale {
    /// From a flow just read, what happens from now on is
    /// what the picture does not show.
    pub fn watch(server: &Server, ctx: &egui::Context, instance: &str, project: &str) -> Stale {
        let base = ask(server, ctx, instance, project, 0);
        Stale { base: Some(base), next_at: ctx.input(|i| i.time) + EVERY_S, focused: true, ..Default::default() }
    }

    /// Picks up the answers, and asks again when the window comes back to
    /// the front or when it is time to. An unreadable feed leaves the last
    /// answer where it was: it says neither that nothing changed nor that
    /// something did; a baseline that cannot be read leaves nothing to
    /// compare with, and the pill stays away rather than guess.
    pub fn tick(&mut self, server: &Server, ctx: &egui::Context, instance: &str, project: &str) {
        if let Some(got) = self.base.as_mut().and_then(|t| t.ready()) {
            if let Ok(r) = got {
                self.since = r.newest;
            }
            self.base = None;
        }
        if let Some(got) = self.check.as_mut().and_then(|t| t.ready()) {
            if let Ok(r) = std::mem::replace(got, Err(String::new())) {
                self.answer = Some(r);
            }
            self.check = None;
        }
        let (now, focused) = ctx.input(|i| (i.time, i.focused));
        let back = focused && !self.focused;
        self.focused = focused;
        if self.since == 0 || self.check.is_some() || !focused {
            return;
        }
        if back || now >= self.next_at {
            self.next_at = now + EVERY_S;
            self.check = Some(ask(server, ctx, instance, project, self.since));
        } else {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(self.next_at - now));
        }
    }

    /// The pill's word, while others have changed something.
    pub fn text(&self) -> Option<String> {
        let r = self.answer.as_ref().filter(|r| !r.objects.is_empty())?;
        let n = r.objects.len();
        let s = if n > 1 { "s" } else { "" };
        let more = if r.more { "+" } else { "" };
        Some(tr(format!("{n}{more} object{s} changed by others"), format!("{n}{more} objet{s} modifié{s} par d'autres")))
    }

    /// What it was, by whom: the pill's `title`.
    pub fn tip(&self) -> String {
        let Some(r) = &self.answer else { return String::new() };
        let who = |login: &String| r.people.get(login).cloned().unwrap_or_else(|| login.clone());
        let mut lines: Vec<String> = r
            .objects
            .iter()
            .take(8)
            .map(|o| format!("{} ({}) · {} · {}", o.name, o.r#type.to_lowercase(), o.actions.join(", "), o.users.iter().map(who).collect::<Vec<_>>().join(", ")))
            .collect();
        if r.objects.len() > lines.len() {
            let n = r.objects.len() - lines.len();
            lines.push(tr(format!("… and {n} more"), format!("… et {n} autres")));
        }
        if !r.me_unread.is_empty() {
            lines.push(tr(format!("Your own actions are counted: {}.", r.me_unread), format!("Vos propres actions sont comptées : {}.", r.me_unread)));
        }
        lines.push(tr("Click: reload the flow from DSS (R).", "Clic : recharger le flow depuis DSS (R).").into());
        lines.join("\n")
    }
}

fn ask(server: &Server, ctx: &egui::Context, instance: &str, project: &str, since: i64) -> Task<Result<StaleResponse, String>> {
    let (s, i, p) = (server.clone(), instance.to_string(), project.to_string());
    Task::spawn(ctx, async move {
        let client = s.client(&i).map_err(|e| format!("{e:#}"))?;
        s.flow_stale(&client, &p, since).await.map_err(|e| format!("{e:#}"))
    })
}
