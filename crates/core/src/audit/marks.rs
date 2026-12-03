//! What a person did to the panels of a check, and the panels of a file that was marked before.
//!
//! Every change is an `Operation` of the record (`Picturing::log`), which is only ever added to: one taken back stays,
//! and the taking back is another. It is read off the record before and after the change, so whatever changes panels is
//! in it. The last state of a record is not enough to learn from: a box removed was wrong, one only unticked was right and
//! not wanted, and one never drawn says nothing at all.
//!
//! A file is known by its bytes (`Source::sum`). Handed in again, in another conversation or after the program went
//! down, it goes on from where it was left (`Picturing::carry`): its figures, their panels, what was done to them and what
//! was compared of them, under numbers of the record they come into.

use super::panels::Box4;
use super::pictures::{Kept, Lead, Like, Picturing};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One thing done to a panel or a figure.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Operation {
    pub at: String,
    /// `draw`, `move`, `resize`, `tick`, `untick` and `remove` of a panel; `cut`, a unit of a panel the person cut into rows and
    /// columns, each by itself; `propose`, panels looked for in a figure that had none; `add_figure` and `remove_figure`, with all panels of it; `restore`, a panel back by an undo or redo.
    pub what: String,
    /// `undo` or `redo`, when that did it.
    pub by: String,
    pub figure: usize,
    /// 0 when it was done to a figure.
    pub panel: usize,
    /// The panel it is a unit of; 0 for a whole.
    pub of: usize,
    /// The page the figure is on and the file it is of (`Source::sum`): the figure may be gone.
    pub page: usize,
    pub file: String,
    pub from: Option<Box4>,
    pub to: Option<Box4>,
}

impl Picturing {
    /// What was done since `before` goes into the log.
    pub fn log(&mut self, before: &Picturing, by: &str) {
        let at = crate::time::now_iso();
        let of = |run: &Picturing, figure: usize| run.figure(figure).map(|one| (one.page, run.sources.get(one.source).map(|source| source.sum.clone()).unwrap_or_default())).unwrap_or_default();
        let one = |run: &Picturing, what: &str, figure: usize, panel: usize, from: Option<Box4>, to: Option<Box4>| {
            let (page, file) = of(run, figure);
            let whole = run.panel(panel).map_or(0, |panel| panel.of);
            Operation { at: at.clone(), what: what.into(), by: by.into(), figure, panel, of: whole, page, file, from, to }
        };
        let mut done = vec![];
        for figure in before.figures.iter().filter(|figure| self.figure(figure.id).is_none()) { done.push(one(before, "remove_figure", figure.id, 0, None, None)) }
        for figure in self.figures.iter().filter(|figure| before.figure(figure.id).is_none()) { done.push(one(self, "add_figure", figure.id, 0, None, None)) }
        // The panels of a figure that came or went did so with it.
        let both = |figure: usize| before.figure(figure).is_some() && self.figure(figure).is_some();
        for panel in before.panels.iter().filter(|panel| both(panel.figure) && self.panel(panel.id).is_none()) { done.push(one(before, "remove", panel.figure, panel.id, Some(panel.rect), None)) }
        for panel in self.panels.iter().filter(|panel| both(panel.figure)) {
            let Some(was) = before.panel(panel.id) else {
                done.push(one(self, if !by.is_empty() { "restore" } else if panel.by_hand && panel.of > 0 { "cut" } else if panel.by_hand { "draw" } else { "propose" }, panel.figure, panel.id, None, Some(panel.rect)));
                continue;
            };
            let size = |[x0, y0, x1, y1]: Box4| (x1 - x0, y1 - y0);
            if was.rect != panel.rect { done.push(one(self, if size(was.rect) == size(panel.rect) { "move" } else { "resize" }, panel.figure, panel.id, Some(was.rect), Some(panel.rect))) }
            if was.left != panel.left { done.push(one(self, if panel.left { "untick" } else { "tick" }, panel.figure, panel.id, None, None)) }
        }
        self.operations.extend(done);
    }

    /// The move last logged went on: the presses of an arrow that follow one another are one move, of the panel and of the units
    /// that go with it.
    pub fn moved_on(&mut self, panel: usize) {
        let now: BTreeMap<usize, Box4> = self.panels.iter().filter(|one| one.id == panel || panel > 0 && one.of == panel).map(|one| (one.id, one.rect)).collect();
        let at = crate::time::now_iso();
        for last in self.operations.iter_mut().rev().take(now.len()).take_while(|last| last.what == "move") {
            let Some(rect) = now.get(&last.panel) else { break };
            (last.to, last.at) = (Some(*rect), at.clone());
        }
    }

    /// The box a panel was proposed with; none for one a person drew, or of which that is not known any more.
    pub fn proposed(&self, id: usize) -> Option<Box4> {
        let mut done = self.operations.iter().filter(|one| one.panel == id);
        if done.clone().any(|one| matches!(one.what.as_str(), "draw" | "cut")) { return None }
        let first = done.find_map(|one| one.from.or(one.to));
        first.or_else(|| self.panel(id).filter(|panel| !panel.by_hand).map(|panel| panel.rect))
    }

    /// Whether there is something to go on from in a file: a person did something to its panels, or they were compared.
    pub fn worked_on(&self, source: usize) -> bool {
        let Some(file) = self.sources.get(source) else { return false };
        let mut panels = self.panels.iter().filter(|panel| self.figure(panel.figure).is_some_and(|figure| figure.source == source));
        // A record of an earlier build has no log: a panel that says why it is left out was never decided on.
        self.figures.iter().any(|figure| figure.source == source) && (!file.sum.is_empty() && self.operations.iter().any(|one| one.file == file.sum) || !self.checks.is_empty() || self.stopped.is_some() || panels.any(|panel| panel.by_hand || panel.left && panel.why.is_empty()))
    }

    /// A file of this record is one an earlier record holds too, as its `at`th: what is there of it comes into this one,
    /// in place of reading it. `then` names its pictures as they are called here. The leads come along where both are of
    /// that one file, and of several those a person took down in it. What comes back is the number each panel got here.
    pub fn carry(&mut self, source: usize, then: &Picturing, at: usize) -> BTreeMap<usize, usize> {
        let Some(file) = then.sources.get(at) else { return BTreeMap::new() };
        let alone = self.sources.len() == 1 && then.sources.len() == 1 && self.figures.is_empty();
        let figures: Vec<_> = then.figures.iter().filter(|figure| figure.source == at).cloned().collect();
        let mut numbers: BTreeMap<usize, usize> = BTreeMap::new();
        let mut next = self.next.max(1);
        let mut number = |id: usize| *numbers.entry(id).or_insert_with(|| { next += 1; next - 1 });
        let sum = self.sources.get(source).map(|source| source.sum.clone()).unwrap_or_default();
        if let Some(here) = self.sources.get_mut(source) { (here.pages, here.error) = (file.pages, String::new()) }
        let own: Vec<usize> = figures.iter().map(|figure| figure.id).collect();
        for mut figure in figures {
            (figure.id, figure.source) = (number(figure.id), source);
            self.figures.push(figure);
        }
        for panel in then.panels.iter().filter(|panel| own.contains(&panel.figure)) {
            let mut panel = panel.clone();
            (panel.id, panel.figure, panel.of) = (number(panel.id), number(panel.figure), if panel.of == 0 { 0 } else { number(panel.of) });
            self.panels.push(panel);
        }
        for done in then.operations.iter().filter(|done| own.contains(&done.figure) || !sum.is_empty() && done.file == sum) {
            let mut done = done.clone();
            (done.figure, done.panel, done.of, done.file) = (number(done.figure), if done.panel == 0 { 0 } else { number(done.panel) }, if done.of == 0 { 0 } else { number(done.of) }, sum.clone());
            self.operations.push(done);
        }
        self.next = next;
        self.touched();
        self.settle();
        let leads: Vec<Lead> = then.leads.iter().filter(|lead| !alone && !lead.cut).filter_map(|lead| renumbered(lead, &numbers)).collect();
        self.take_own(&leads);
        if alone {
            self.leads = then.leads.iter().filter_map(|lead| renumbered(lead, &numbers)).collect();
            (self.checks, self.untraced, self.stopped) = (then.checks.clone(), then.untraced, then.stopped);
            self.struck = then.struck.iter().filter_map(|(kind, a, b)| Some((kind.clone(), *numbers.get(a)?, *numbers.get(b)?))).collect();
        }
        numbers
    }
}

/// A lead under the numbers its panels have in another record; none when one of them is not in it.
fn renumbered(lead: &Lead, numbers: &BTreeMap<usize, usize>) -> Option<Lead> {
    let also = lead.also.iter().map(|id| numbers.get(id).copied()).collect::<Option<Vec<_>>>()?;
    Some(Lead { first: *numbers.get(&lead.first)?, second: *numbers.get(&lead.second)?, also, ..lead.clone() })
}

impl Kept {
    /// What was compared in an earlier record, of the panels that came into another one under `numbers`.
    pub fn carry(&mut self, then: &Kept, numbers: &BTreeMap<usize, usize>) {
        let of = |id: &usize| numbers.get(id).copied();
        self.age();
        let then = &{ let mut then = then.clone(); then.age(); then };
        self.blind.extend(then.blind.iter().filter_map(|(a, b)| Some((of(a)?, of(b)?))));
        self.like.extend(then.like.iter().filter_map(|(id, like)| Some((of(id)?, like.iter().filter_map(|one| Some(Like { panel: of(&one.panel)?, ..*one })).collect::<Vec<_>>()))));
        self.boxes.extend(then.boxes.iter().filter_map(|(id, rect)| Some((of(id)?, *rect))));
        self.done.extend(then.done.iter().filter_map(|(a, b)| Some((of(a)?, of(b)?))));
        self.found.extend(then.found.iter().filter_map(|(a, b, how)| Some((of(a)?, of(b)?, how.clone()))));
        self.small.extend(then.small.iter().filter_map(of));
        self.traced.extend(then.traced.iter().filter_map(|(id, (readable, leads))| Some((of(id)?, (*readable, leads.iter().filter_map(|lead| renumbered(lead, numbers)).collect())))));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audit::pictures::{Compared, Figure, Proposed, Source, Stage};

    fn file(name: &str, sum: &str) -> Source {
        Source { name: name.into(), sum: sum.into(), pages: 4, ..Default::default() }
    }

    fn marked() -> Picturing {
        let mut run = Picturing::new("paper", vec![]);
        let figure = |page: usize| Figure { page, picture: format!("p{page}.png"), w: 600, h: 400, ..Default::default() };
        let panel = |x: usize| Proposed { rect: [x, 0, x + 100, 90], left: false, why: "", units: vec![] };
        run.found(vec![file("paper.pdf", "aa")], vec![(figure(1), vec![panel(0), panel(200), panel(400)]), (figure(2), vec![panel(0)])]);
        run
    }

    fn done(run: &mut Picturing, by: &str, change: impl FnOnce(&mut Picturing)) {
        let before = run.clone();
        change(run);
        run.log(&before, by);
    }

    #[test]
    fn everything_done_to_the_panels_is_in_the_log() {
        let mut run = marked();
        let ids: Vec<usize> = run.panels.iter().map(|panel| panel.id).collect();
        let (one, two) = (run.figures[0].id, run.figures[1].id);
        done(&mut run, "", |run| run.reshape(ids[0], [5, 0, 105, 90]));
        // The move goes on: one entry, from where it began.
        run.reshape(ids[0], [9, 0, 109, 90]);
        run.moved_on(ids[0]);
        done(&mut run, "", |run| run.reshape(ids[0], [9, 0, 120, 90]));
        done(&mut run, "", |run| run.leave(ids[1], true));
        let before = run.clone();
        done(&mut run, "", |run| run.remove(ids[2]));
        done(&mut run, "undo", |run| run.back_to(before.clone()));
        done(&mut run, "redo", |run| run.remove(ids[2]));
        done(&mut run, "", |run| { run.draw(one, [1, 1, 50, 50], ""); });
        done(&mut run, "", |run| run.give_back(two));
        // Nothing done is nothing logged.
        done(&mut run, "", |_| {});
        let said: Vec<(&str, &str, usize)> = run.operations.iter().map(|one| (one.what.as_str(), one.by.as_str(), one.panel)).collect();
        let drawn = run.panels.last().unwrap().id;
        assert_eq!(said, vec![("move", "", ids[0]), ("resize", "", ids[0]), ("untick", "", ids[1]), ("remove", "", ids[2]), ("restore", "undo", ids[2]), ("remove", "redo", ids[2]), ("draw", "", drawn), ("remove_figure", "", 0)]);
        assert_eq!((run.operations[0].from, run.operations[0].to), (Some([0, 0, 100, 90]), Some([9, 0, 109, 90])));
        assert!(run.operations.iter().all(|one| one.file == "aa") && run.operations.last().unwrap().page == 2);
        // As they were proposed, whatever came of them.
        assert_eq!([ids[0], ids[1], ids[2], drawn].map(|id| run.proposed(id)), [Some([0, 0, 100, 90]), Some([200, 0, 300, 90]), Some([400, 0, 500, 90]), None]);
    }

    #[test]
    fn a_cut_by_hand_is_in_the_log_and_goes_on_with_its_file() {
        let mut run = marked();
        let whole = run.panels[0].id;
        done(&mut run, "", |run| { run.part(whole, 3, 1); });
        let units: Vec<usize> = run.units(whole).map(|unit| unit.id).collect();
        assert_eq!(run.operations.iter().map(|one| (one.what.as_str(), one.panel, one.of, one.to)).collect::<Vec<_>>(), vec![("cut", units[0], whole, Some([0, 0, 100, 30])), ("cut", units[1], whole, Some([0, 30, 100, 60])), ("cut", units[2], whole, Some([0, 60, 100, 90]))]);
        assert!(run.worked_on(0) && run.proposed(units[1]).is_none() && run.proposed(whole).is_some());
        // The panel moved on takes them along, in one move of each.
        done(&mut run, "", |run| run.reshape(whole, [5, 0, 105, 90]));
        run.reshape(whole, [9, 0, 109, 90]);
        run.moved_on(whole);
        assert_eq!(run.operations[3..].iter().map(|one| (one.what.as_str(), one.panel, one.from.unwrap()[0], one.to.unwrap()[0])).collect::<Vec<_>>(), vec![("move", whole, 0, 9), ("move", units[0], 0, 9), ("move", units[1], 0, 9), ("move", units[2], 0, 9)]);
        // Read back, and in another record: units of the same panel, under its number there.
        let then: Picturing = serde_json::from_str(&serde_json::to_string(&run).unwrap()).unwrap();
        assert_eq!(then, run);
        let mut more = marked();
        let first = more.reading(vec![file("other.pdf", "aa")]);
        more.read(first, vec![file("other.pdf", "aa")], vec![]);
        let numbers = more.carry(first, &then, 0);
        assert_eq!(more.units(numbers[&whole]).map(|unit| unit.id).collect::<Vec<_>>(), units.iter().map(|id| numbers[id]).collect::<Vec<_>>());
        assert_eq!(more.operations[0].of, numbers[&whole]);
    }

    #[test]
    fn a_file_marked_before_goes_on_from_there() {
        let mut then = marked();
        assert!(!then.worked_on(0));
        let ids: Vec<usize> = then.panels.iter().map(|panel| panel.id).collect();
        done(&mut then, "", |run| run.reshape(ids[0], [5, 0, 105, 90]));
        done(&mut then, "", |run| run.remove(ids[1]));
        assert!(then.worked_on(0) && !then.worked_on(1));
        let mut kept = Kept::default();
        kept.fit(&then);
        kept.done.insert((ids[0], ids[2]));
        kept.traced.insert(ids[0], (true, vec![]));
        then.finish(Compared { leads: vec![Lead { id: 1, kind: "reuse".into(), first: ids[0], second: ids[2], ..Default::default() }], checks: vec!["one".into()], ..Default::default() });
        // Into a record of its own: the panels as they were left, the log, the leads.
        let mut run = Picturing::new("again", vec![]);
        run.read(0, vec![file("copy.pdf", "aa")], vec![]);
        assert_eq!(run.stage, Stage::Finding);
        let numbers = run.carry(0, &then, 0);
        assert_eq!(run.panels.iter().map(|panel| panel.rect).collect::<Vec<_>>(), then.panels.iter().map(|panel| panel.rect).collect::<Vec<_>>());
        assert_eq!((run.stage, run.error.as_str(), run.figures.len(), run.operations.len(), run.settled()), (Stage::Choosing, "", 2, 2, true));
        assert_eq!((run.leads[0].first, run.proposed(numbers[&ids[1]])), (numbers[&ids[0]], Some([200, 0, 300, 90])));
        assert!(run.worked_on(0));
        // Beside other files: numbers of its own, what was compared under them, and no leads.
        let mut more = marked();
        let first = more.reading(vec![file("other.pdf", "aa")]);
        more.read(first, vec![file("other.pdf", "aa")], vec![]);
        let own = more.panels.len();
        let numbers = more.carry(first, &then, 0);
        let mut all: Vec<usize> = more.panels.iter().map(|panel| panel.id).chain(more.figures.iter().map(|figure| figure.id)).collect();
        all.sort();
        all.dedup();
        assert_eq!((all.len(), more.panels.len(), more.leads.len()), (more.panels.len() + more.figures.len(), own + 3, 0));
        assert!(all.iter().all(|id| *id < more.next) && more.panels[own..].iter().all(|panel| more.figure(panel.figure).unwrap().source == first));
        let mut carried = Kept::default();
        carried.carry(&kept, &numbers);
        carried.fit(&more);
        assert!(carried.done.contains(&(numbers[&ids[0]], numbers[&ids[2]])) && carried.traced.contains_key(&numbers[&ids[0]]));
        // How like they are comes along, or that it is not known; and, of several files, what a person took down.
        kept.like.insert(ids[0], vec![Like { panel: ids[2], points: 8, gist: 900 }, Like { panel: 99, points: 5, gist: 1 }]);
        carried.carry(&kept, &numbers);
        assert_eq!((carried.like[&numbers[&ids[0]]].clone(), carried.blind.len()), (vec![Like { panel: numbers[&ids[2]], points: 8, gist: 900 }], 0));
        kept.likened = false;
        carried.carry(&kept, &numbers);
        assert_eq!(carried.blind.iter().copied().collect::<Vec<_>>(), vec![(numbers[&ids[0]], numbers[&ids[2]])]);
        then.note(ids[2], then.panels.last().unwrap().id, None);
        let mut more = marked();
        let first = more.reading(vec![file("other.pdf", "aa")]);
        more.read(first, vec![file("other.pdf", "aa")], vec![]);
        let numbers = more.carry(first, &then, 0);
        assert_eq!(more.leads.iter().map(|lead| (lead.first, lead.is_own())).collect::<Vec<_>>(), vec![(numbers[&ids[2]], true)]);
    }
}
