//! The `schedule` snapshot a running server writes for the viewer's Schedule page
//! (`rule:testing/the-schedule-and-the-queues-are-snapshots`): every `[[schedule]]` entry, whether
//! this server armed it and why not, when it runs next, and how its last fire went.
//!
//! **It is read from the configuration and the arming, not from the ticker.** [`Listed::arm`]
//! reads each entry the way `nvs_server::arm` names it, and an entry that arm did not return is
//! not armed, with arm's own note as the reason. The next minute is asked of the same
//! [`Cron::next_after`] the ticker asks, from the clock, when the snapshot is written. So the
//! ticker in `nvs-server` needs no hook, and the snapshot cannot say an entry armed that did not.
//!
//! **When it is written.** At the start and at each reload that re-arms the roster
//! ([`Listed::arm`]), and after each fire, a fire that was not started included
//! ([`Listed::fired`]). Only the core that ticks the roster has a `Listed`, so a process writes one
//! snapshot per event and not one per core.
//!
//! **What it spends:** per process, one entry per `[[schedule]]` entry and the message of its last
//! fire, at most [`spool::TEST_MESSAGE_MAX`]. Per arming and per fire, one snapshot built and
//! handed to [`spool::server_record`], which keeps it only where `[debug] store` is on.

use jiff::ZonedDateTime;
use jiff::tz::TimeZone;
use nvs_config::schedule::{Cron, zone_of};
use nvs_runtime::spool::{self, FireOutcome, Record, ScheduleEntry, ScheduleFire};

/// What the ticking core knows about each `[[schedule]]` entry.
#[derive(Debug, Default)]
pub(crate) struct Listed {
    /// Each entry, in the configuration's order, with its expression and zone where it is an
    /// armed `cron` entry.
    entries: Vec<(ScheduleEntry, Option<(Cron, TimeZone)>)>,
}

impl Listed {
    /// Reads every entry of `schedule` after `nvs_server::arm` armed `armed` from it and wrote
    /// `notes`, keeps each entry's last fire across the reload, and writes the snapshot.
    pub(crate) fn arm(
        &mut self,
        schedule: &[nvs_config::tree::Schedule],
        armed: &[String],
        notes: &[String],
    ) {
        let before = std::mem::take(&mut self.entries);
        for (index, entry) in schedule.iter().enumerate() {
            // `nvs_server::arm`'s own naming, so a name here is the name its notes quote.
            let name = match entry.name.as_deref().map(str::trim) {
                Some(name) if !name.is_empty() => name.to_owned(),
                _ => format!("entry {}", index + 1),
            };
            let is_armed = armed.contains(&name);
            let quoted = format!("`{name}`");
            let reason = (!is_armed).then(|| {
                notes
                    .iter()
                    .find(|note| note.contains(&quoted))
                    .cloned()
                    .unwrap_or_else(|| "The scheduler did not arm it.".to_owned())
            });
            let cron = entry
                .cron
                .as_deref()
                .filter(|_| is_armed)
                .and_then(|expression| Cron::parse(expression).ok())
                .zip(zone_of(entry.timezone.as_deref()).ok());
            let last = before
                .iter()
                .find(|(old, _)| old.name == name)
                .and_then(|(old, _)| old.last.clone());
            self.entries.push((
                ScheduleEntry {
                    name,
                    script: entry.script.clone().unwrap_or_default(),
                    cron: entry.cron.clone(),
                    on: entry.on.clone(),
                    timezone: entry.timezone.clone(),
                    fleet: entry.scope.as_deref().map(str::trim) == Some("fleet"),
                    armed: is_armed,
                    reason,
                    next_us: None,
                    last,
                },
                cron,
            ));
        }
        self.write();
    }

    /// Records how the last fire of the entry named `name` went, and writes the snapshot.
    pub(crate) fn fired(&mut self, name: &str, outcome: FireOutcome, message: Option<&str>) {
        let Some((entry, _)) = self
            .entries
            .iter_mut()
            .find(|(entry, _)| entry.name == name)
        else {
            return;
        };
        entry.last = Some(ScheduleFire {
            at_us: spool::unix_micros(std::time::SystemTime::now()),
            outcome,
            message: message.map(spool::Test::message),
        });
        self.write();
    }

    /// The snapshot as of now: each armed `cron` entry's next minute asked of the clock.
    pub(crate) fn snapshot(&self, now: &ZonedDateTime) -> spool::Schedule {
        let entries = self
            .entries
            .iter()
            .map(|(entry, cron)| {
                let mut entry = entry.clone();
                entry.next_us = cron
                    .as_ref()
                    .and_then(|(cron, zone)| cron.next_after(&now.with_time_zone(zone.clone())))
                    .and_then(|next| u64::try_from(next.timestamp().as_microsecond()).ok());
                entry
            })
            .collect();
        spool::Schedule { entries }
    }

    /// Hands the snapshot to the server's own writer.
    fn write(&self) {
        spool::server_record(Record::Schedule(self.snapshot(&ZonedDateTime::now())));
    }
}

#[cfg(test)]
mod tests {
    use nvs_runtime::spool::FireOutcome;

    use super::Listed;

    fn entry(
        name: Option<&str>,
        cron: Option<&str>,
        on: Option<&str>,
    ) -> nvs_config::tree::Schedule {
        nvs_config::tree::Schedule {
            name: name.map(str::to_owned),
            script: Some("jobs/run.nvs".to_owned()),
            cron: cron.map(str::to_owned),
            on: on.map(str::to_owned),
            ..nvs_config::tree::Schedule::default()
        }
    }

    /// Every entry is listed, an armed `cron` entry has its next minute, an entry arm did not
    /// return has arm's note as its reason, an unnamed one is named as arm names it, and a fire
    /// that did not start keeps its reason across a reload.
    #[test]
    fn schedule_state_lists_every_entry_and_why_one_did_not_start() {
        let schedule = vec![
            entry(Some("receipts"), Some("*/5 * * * *"), None),
            entry(Some("report"), Some("0 3 * * *"), None),
            entry(None, None, Some("start")),
        ];
        let armed = vec!["receipts".to_owned(), "entry 3".to_owned()];
        let notes =
            vec!["`report` is `scope = \"fleet\"` and is not armed on this host".to_owned()];
        let mut listed = Listed::default();
        listed.arm(&schedule, &armed, &notes);
        listed.fired(
            "receipts",
            FireOutcome::NotStarted,
            Some("jobs/run.nvs does not compile"),
        );

        let now = jiff::ZonedDateTime::now();
        let snapshot = listed.snapshot(&now);
        let names: Vec<&str> = snapshot
            .entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(names, ["receipts", "report", "entry 3"]);
        let [receipts, report, start] = &snapshot.entries[..] else {
            unreachable!()
        };
        assert!(receipts.armed && receipts.reason.is_none());
        let next = receipts
            .next_us
            .expect("an armed cron entry has its next minute");
        let now_us = u64::try_from(now.timestamp().as_microsecond()).unwrap();
        assert!(next > now_us && next <= now_us + 5 * 60 * 1_000_000);
        assert!(!report.armed);
        assert_eq!(report.reason.as_deref(), Some(notes[0].as_str()));
        assert_eq!(
            report.next_us, None,
            "an entry that is not armed has no next run"
        );
        assert!(start.armed && start.next_us.is_none() && start.on.as_deref() == Some("start"));

        // A reload keeps the last fire of an entry that is still there.
        listed.arm(&schedule, &armed, &notes);
        let last = listed.snapshot(&now).entries[0]
            .last
            .clone()
            .expect("the last fire");
        assert_eq!(last.outcome, FireOutcome::NotStarted);
        assert_eq!(
            last.message.as_deref(),
            Some("jobs/run.nvs does not compile")
        );
    }
}
