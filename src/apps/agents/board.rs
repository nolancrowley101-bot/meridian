//! The board of a team: its cards in columns, to look at, move with the mouse, add to and change while the agents work.
use super::*;

const COLS: [(&str, &[&str], &str); 4] = [("To do", &["todo"], "todo"), ("Doing", &["doing"], "doing"), ("Needs you", &["asking", "stuck"], ""), ("Done", &["done"], "done")];
/// A card that is held: which one, where the mouse went down, where on the card, and whether it has moved.
struct Drag { id: String, from: (f32, f32), off: (f32, f32), w: f32, on: bool }
#[derive(Default)]
pub struct Board { drag: Option<Drag>, cols: [Scroll; 4], menu: (String, Vec<&'static str>) }

fn col(c: &J) -> usize { COLS.iter().position(|k| k.1.contains(&c["status"].str())).unwrap_or(0) }
/// What stands below the title of a card, and whether it asks for the user.
fn below(c: &J, all: &[J]) -> (String, bool) {
    match c["status"].str() {
        "doing" => (c["now"].str().lines().next().unwrap_or("").into(), false), "asking" => ("Waiting for your answer".into(), true), "stuck" => (c["note"].str().into(), true), "done" => (c["result"].str().trim().replace(['\n', '*', '#', '`'], " "), false),
        _ => { let a: Vec<&str> = c["after"].arr().iter().filter_map(|a| all.iter().find(|x| x["id"].str() == a.str() && x["status"].str() != "done")).map(|x| x["title"].str()).collect(); (if a.is_empty() { String::new() } else { format!("After {}", a.join(", ")) }, false) }
    }
}

impl Agents {
    fn card_height(c: &J, all: &[J], w: f32) -> f32 { let n = font::wrap(c["title"].str(), 13.5, Weight::Medium, w - 24.0).len().clamp(1, 3); let s = below(c, all).0; 20.0 + n as f32 * 18.0 + if s.is_empty() { 0.0 } else { 4.0 + font::wrap(&s, 12.0, Weight::Regular, w - 24.0).len().min(2) as f32 * 16.0 } }
    fn draw_card(&self, ui: &mut Ui, c: &J, all: &[J], q: Rect, hot: bool, held: bool) {
        let t = ui.t.clone(); let (s, ask) = below(c, all); if held { ui.cv.shadow(q, 10.0, 22.0, 8.0, 0x60000000); } let bg = if t.dark { rgb(0x30343d) } else { rgb(0xffffff) }; ui.cv.rrect(q, 10.0, if hot { mix(bg, t.accent, 0.07) } else { bg }); ui.cv.stroke_rrect(q, 10.0, 1.0, if ask { alpha(t.accent, 0.75) } else { t.line });
        let mut y = q.y + 10.0; let l = font::wrap(c["title"].str(), 13.5, Weight::Medium, q.w - 24.0); for (i, s) in l.iter().take(3).enumerate() { let s = if i == 2 && l.len() > 3 { font::ellipsize(&format!("{s}…  "), 13.5, Weight::Medium, q.w - 24.0) } else { s.clone() }; ui.cv.text(q.x + 12.0, y, 13.5, Weight::Medium, t.text, &s); y += 18.0; } y += 4.0;
        let l = font::wrap(&s, 12.0, Weight::Regular, q.w - 24.0); if !s.is_empty() { for (i, s) in l.iter().take(2).enumerate() { let s = if i == 1 && l.len() > 2 { font::ellipsize(&format!("{s} {}", l[2]), 12.0, Weight::Regular, q.w - 24.0) } else { s.clone() }; ui.cv.text(q.x + 12.0, y, 12.0, Weight::Regular, if ask { t.accent } else { t.dim }, &s); y += 16.0; } }
    }
    pub fn open_card(&mut self, ui: &mut Ui, c: &J) {
        let m = c["task"].str(); if !m.is_empty() && self.sh.get().tasks.iter().any(|t| t["id"].str() == m) { self.select(m); ui.again = true; }
        else if c["status"].str() == "todo" { self.dlg = Dlg::Card(c["id"].str().into(), c["title"].str().into(), c["text"].str().into()); ui.focus_field("ctitle", None); }
    }
    fn move_card(&mut self, ui: &mut Ui, c: &J, to: &str, before: Option<&str>) {
        if c["status"].str() == "done" && to != "done" { self.dlg = Dlg::Again(c["id"].str().into(), c["title"].str().into(), String::new()); ui.focus_field("again", None); return; }
        let mut q = jo! {"op": "card", "id": &self.sel, "do": "move", "card": c["id"].str(), "to": to}; if let Some(b) = before { q.set("before", b); } self.tell(q);
    }
    pub fn board(&mut self, ui: &mut Ui, b: Rect, meta: &J) {
        let t = ui.t.clone(); let cards = meta["cards"].arr().to_vec(); let x = b.x + 20.0; let w = b.w - 40.0; let st = meta["status"].str(); let busy = st == "working" || st == "asking"; let done = cards.iter().filter(|c| col(c) == 3).count(); let n = meta["changes"].int();
        // how the whole is going, and what the user can do about it
        let mut r = b.right() - 20.0; let mut put = |ui: &mut Ui, w: f32, s: &str, k: Kind| { r -= w; let h = ui.btn(rect(r, b.y + 14.0, w, 32.0), s, k); r -= 10.0; h };
        if busy { if put(ui, 76.0, "Stop", Kind::Plain) { self.tell(jo! {"op": "stop", "id": &self.sel}); } } else if done < cards.len() { if put(ui, 86.0, "Go On", Kind::Primary) { self.tell(jo! {"op": "team_go", "id": &self.sel}); } } else if n > 0 && put(ui, 138.0, &format!("Review {n} Change{}", if n == 1 { "" } else { "s" }), Kind::Primary) { self.view = 1; self.sh.get().changes = None; ui.again = true; }
        if put(ui, 92.0, "Add Card", Kind::Plain) { self.dlg = Dlg::Card(String::new(), String::new(), String::new()); ui.focus_field("ctitle", None); } if st == "asking" && put(ui, 84.0, "Answer", Kind::Primary) { self.view = 0; self.stick = true; ui.again = true; }
        let tw = r - x; let ix = if busy { self.spin(ui, x + 9.0, b.y + 30.0, 7.0); 28.0 } else { 0.0 }; let head = if cards.is_empty() { if busy { "Making a plan".into() } else { "No cards yet".to_string() } } else { format!("{done} of {} done", cards.len()) };
        let note = if st == "asking" { "The agent that leads has a question".to_string() } else { meta["note"].str().to_string() }; let one = note.is_empty() || note == head || note == format!("{done} of {} cards done", cards.len()); ui.cv.text_in(rect(x + ix, b.y + if one { 20.0 } else { 11.0 }, tw - ix, 20.0), Align::Left, 14.5, Weight::Bold, t.text, &head); if !one { ui.cv.text_in(rect(x + ix, b.y + 31.0, tw - ix, 18.0), Align::Left, 12.5, Weight::Regular, t.dim, &note); }
        let bar = rect(x, b.y + 58.0, w, 4.0); ui.cv.rrect(bar, 2.0, t.press); if !cards.is_empty() && done > 0 { ui.cv.rrect(rect(bar.x, bar.y, w * done as f32 / cards.len() as f32, 4.0), 2.0, t.good); }
        if cards.is_empty() { let q = rect(b.cx() - 210.0, b.y + b.h * 0.36, 420.0, 70.0); let s = if busy { "The agent that leads looks at the job first and splits it into cards. They appear here, and a few agents start on them." } else { "Add a card yourself, or go to the conversation and ask for a plan." }; for (i, l) in font::wrap(s, 13.5, Weight::Regular, q.w).iter().enumerate() { ui.cv.text_in(rect(q.x, q.y + i as f32 * 20.0, q.w, 20.0), Align::Center, 13.5, Weight::Regular, t.dim, l); } return; }

        let cw = ((w - 36.0) / 4.0).floor(); let top = b.y + 76.0; let h = b.bottom() - 16.0 - top; let at = |i: usize| rect(x + i as f32 * (cw + 12.0), top, cw, h); let mut drag = self.board.drag.take(); let live = ui.live(); if !live || drag.as_ref().is_some_and(|d| !cards.iter().any(|c| c["id"].str() == d.id)) { drag = None; }
        if let Some(d) = &mut drag { let (dx, dy) = (ui.mouse.0 - d.from.0, ui.mouse.1 - d.from.1); if dx.abs() + dy.abs() > 6.0 { d.on = true; } } let moving = drag.as_ref().filter(|d| d.on).map(|d| d.id.clone()); let over = moving.as_ref().and_then(|_| (0..4).find(|i| { let r = at(*i); ui.mouse.0 >= r.x - 6.0 && ui.mouse.0 < r.right() + 6.0 }));
        let mut before = String::new(); let mut open = None; let mut menu = None;
        for (i, k) in COLS.iter().enumerate() {
            let r = at(i); let v: Vec<&J> = cards.iter().filter(|c| col(c) == i).collect(); let target = over == Some(i) && !k.2.is_empty(); ui.cv.rrect(r, 12.0, if target { mix(t.card, t.accent, 0.12) } else { t.card }); if target { ui.cv.stroke_rrect(r, 12.0, 1.5, alpha(t.accent, 0.6)); }
            let tone = if i == 2 && !v.is_empty() { t.accent } else { t.dim }; let nw = ui.text(r.x + 14.0, r.y + 11.0, 12.5, Weight::Bold, tone, k.0); ui.text(r.x + 14.0 + nw + 7.0, r.y + 11.0, 12.5, Weight::Regular, t.faint, &v.len().to_string()); ui.note(rect(r.x, r.y, r.w, 34.0), "column", &format!("{}, {} card{}", k.0, v.len(), if v.len() == 1 { "" } else { "s" }));
            let l = rect(r.x, r.y + 34.0, r.w, r.h - 42.0); let hs: Vec<f32> = v.iter().map(|c| Self::card_height(c, &cards, cw - 16.0)).collect(); let total = hs.iter().map(|h| h + 8.0).sum::<f32>(); let mut s = self.board.cols[i]; let (old, mut y) = ui.scroll(l, &mut s, total); let mut line = None;
            for (c, h) in v.iter().zip(&hs) {
                let q = rect(r.x + 8.0, y, cw - 16.0, *h); let id = c["id"].str(); if target && line.is_none() && moving.as_deref() != Some(id) && ui.mouse.1 < q.cy() { line = Some(y - 5.0); before = id.into(); } y += h + 8.0; if q.bottom() < l.y || q.y > l.bottom() { continue; }
                if moving.as_deref() == Some(id) { ui.cv.stroke_rrect(q, 10.0, 1.0, t.line); continue; } let hit = ui.hit(hash(id) ^ 0xb0a2d, q, true); ui.kind("card", &format!("{}, {}{}", c["title"].str(), k.0.to_lowercase(), { let s = below(c, &cards).0; if s.is_empty() { s } else { format!(": {}", font::ellipsize(&s, 12.0, Weight::Regular, 500.0)) } })); self.draw_card(ui, c, &cards, q, hit.hot && moving.is_none(), false); if hit.focused { ui.ring(q, 10.0); }
                if hit.hot && ui.pressed { drag = Some(Drag { id: id.into(), from: ui.mouse, off: (ui.mouse.0 - q.x, ui.mouse.1 - q.y), w: q.w, on: false }); } if hit.clicked && moving.is_none() { open = Some((*c).clone()); } if ui.rpressed && ui.over(q) { menu = Some((*c).clone()); }
            }
            if target { let ly = line.unwrap_or(y - 5.0).max(l.y); ui.cv.rrect(rect(r.x + 10.0, ly, cw - 20.0, 2.5), 1.2, t.accent); } ui.end_scroll(l, &s, total, old); self.board.cols[i] = s;
        }
        if let (Some(d), Some(id)) = (&drag, &moving) { if let Some(c) = cards.iter().find(|c| c["id"].str() == id) { let q = rect(ui.mouse.0 - d.off.0, ui.mouse.1 - d.off.1, d.w, Self::card_height(c, &cards, d.w)); self.draw_card(ui, c, &cards, q, false, true); if ui.released { if let Some(i) = over { if !COLS[i].2.is_empty() { let c = c.clone(); self.move_card(ui, &c, COLS[i].2, Some(&before)); } } } } }
        if ui.down && !ui.released { self.board.drag = drag; } else if moving.is_some() { ui.again = true; }
        let mid = hash("card menu"); if let Some(c) = menu { let live = ["doing", "asking"].contains(&c["status"].str()); let mut v: Vec<(&str, &str)> = vec![]; if !c["task"].str().is_empty() { v.push(("Open", "open")); } match c["status"].str() { "todo" => { v.extend([("Edit…", "open"), ("Start Now", "doing"), ("Mark as Done", "done")]); } "done" => v.push(("Do Again…", "todo")), "stuck" => v.extend([("Go On", "doing"), ("Start Over", "todo"), ("Mark as Done", "done")]), _ => v.extend([("Back to To Do", "todo"), ("Mark as Done", "done")]) } v.extend([("-", ""), (if live { "Stop and Delete" } else { "Delete" }, "delete")]); self.board.menu = (c["id"].str().into(), v.iter().map(|v| v.1).collect()); ui.menu(mid, v.iter().map(|v| v.0.to_string()).collect(), ui.mouse.0, ui.mouse.1, 0.0, None); }
        if let Some(i) = ui.pick(mid) { let (id, v) = std::mem::take(&mut self.board.menu); if let (Some(c), Some(k)) = (cards.iter().find(|c| c["id"].str() == id), v.get(i)) { match *k { "" => {} "open" => open = Some(c.clone()), "delete" => self.tell(jo! {"op": "card", "id": &self.sel, "do": "delete", "card": &id}), to => self.move_card(ui, &c.clone(), to, None) } } }
        if let Some(c) = open { self.board.drag = None; self.open_card(ui, &c); }
    }
    /// The windows for a card. True when they are finished.
    pub(super) fn card_dialog(&mut self, ui: &mut Ui, dlg: &mut Dlg) -> bool {
        let t = ui.t.clone(); let mut end = false; let sel = self.sel.clone();
        match dlg {
            Dlg::Card(id, title, text) => {
                let r = ui.dialog(480.0, 330.0, if id.is_empty() { "Add a card" } else { "Change this card" }); let (_, a) = ui.field(rect(r.x, r.y + 2.0, r.w, 34.0), "ctitle", title, "What is it about?", false); let (_, b) = ui.area(rect(r.x, r.y + 46.0, r.w, r.h - 96.0), "ctext", text, "What exactly has to be done? Leave this empty if the title says it all.");
                if ui.btn(rect(r.right() - 218.0, r.bottom() - 32.0, 100.0, 32.0), "Cancel", Kind::Plain) { end = true; } let ok = !title.trim().is_empty() || !text.trim().is_empty(); if (ui.btn(rect(r.right() - 108.0, r.bottom() - 32.0, 108.0, 32.0), if id.is_empty() { "Add" } else { "Save" }, if ok { Kind::Primary } else { Kind::Plain }) || a || b) && ok { self.tell(jo! {"op": "card", "id": &sel, "do": if id.is_empty() { "add" } else { "edit" }, "card": id.as_str(), "title": title.as_str(), "text": text.as_str()}); end = true; }
            }
            Dlg::Again(id, title, text) => {
                let r = ui.dialog(480.0, 270.0, "Do this card again?"); ui.cv.text_in(rect(r.x, r.y - 4.0, r.w, 20.0), Align::Left, 13.5, Weight::Regular, t.dim, title); let (_, b) = ui.area(rect(r.x, r.y + 26.0, r.w, r.h - 76.0), "again", text, "What should be different? You can leave this empty.");
                if ui.btn(rect(r.right() - 218.0, r.bottom() - 32.0, 100.0, 32.0), "Cancel", Kind::Plain) { end = true; } if ui.btn(rect(r.right() - 108.0, r.bottom() - 32.0, 108.0, 32.0), "Do Again", Kind::Primary) || b { self.tell(jo! {"op": "card", "id": &sel, "do": "move", "card": id.as_str(), "to": "todo", "text": text.as_str()}); end = true; }
            }
            _ => {}
        }
        end
    }
}
