// SPDX-License-Identifier: MPL-2.0
//! Pair each MD script with a power-on control under the same normal settings.

use super::{
    AssertUnwindSafe, Change, Path, Report, Serialize, Settings, Status, normal, panic, run_pass,
    strict,
};

#[derive(Serialize)]
pub struct MdReport {
    // Preserve the measured pass, strict replay and class for existing readers.
    #[serde(flatten)]
    measured: Report,
    idle: Idle,
    scripted: bool,
    input_sensitive: bool,
    recent_inputs: Vec<Change>,
    #[serde(skip_serializing_if = "Option::is_none")]
    environment: Option<&'static str>,
}

#[derive(Serialize)]
struct Idle {
    class: &'static str,
    status: Status,
    fields: u64,
    first_picture_field: Option<u64>,
    last_picture_field: Option<u64>,
    longest_black_run: u64,
    stuck: bool,
    black: bool,
    silent: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    stuck_probe: Option<&'static str>,
}

impl Idle {
    // Snapshot before strict replay, which follows the requested script only.
    fn from_normal(report: &Report) -> Self {
        let class = if matches!(report.normal.status, Status::Completed)
            && !report.stuck
            && !report.black
            && report.first_picture_field.is_none()
        {
            "no_picture_yet"
        } else {
            report.classify()
        };
        Self {
            class,
            status: report.normal.status,
            fields: report.normal.fields,
            first_picture_field: report.first_picture_field,
            last_picture_field: report.last_picture_field,
            longest_black_run: report.longest_black_run,
            stuck: report.stuck,
            black: report.black,
            silent: report.silent,
            stuck_probe: report.stuck_probe,
        }
    }

    fn clears_tail(&self, measured: &Report) -> bool {
        matches!(self.status, Status::Completed)
            && matches!(measured.normal.status, Status::Completed)
            && self.fields == measured.normal.fields
            && self.last_picture_field.is_some()
            && !self.black
            && !self.stuck
            && self.stuck_probe != Some("incomplete")
            && (measured.black || measured.stuck)
    }
}

// Input indices start at zero. Change N is the first after completed field N.
fn recent_inputs(script: &[Change], report: &Report) -> Vec<Change> {
    let end = script.partition_point(|change| change.field < report.normal.fields);
    let pivot = report.last_picture_field.unwrap_or(report.normal.fields);
    let at = script[..end].partition_point(|change| change.field < pivot);
    script[at.saturating_sub(6)..end.min(at + 6)].to_vec()
}

// Corpus metadata from #225. Never change execution or infer a requirement
// from a missing picture.
fn environment(sha1: &str) -> Option<&'static str> {
    match sha1 {
        "ec2eef751bc8515bc99293d96f833270916c9af7"
        | "8e0ab87e7d56d8782d01c4f744ea57c793c04325"
        | "c9c18b389a9afc5f30ab5d457f8f72e1966ff1e6" => Some("exercise_peripheral"),
        "9558af3bc8ebc70b83e2f3d0fc9e6df9d33e8389" => Some("receiver_service"),
        _ => None,
    }
}

fn measure(image: &[u8], settings: &Settings, capture: Option<(&Path, &str)>) -> Report {
    let mut report = Report::default();
    if panic::catch_unwind(AssertUnwindSafe(|| {
        normal(image, settings, capture, &mut report);
    }))
    .is_err()
    {
        report.normal.status = Status::Panicked;
    }
    report
}

pub fn sweep(image: &[u8], settings: &Settings, output: &Path, sha1: &str) -> MdReport {
    let mut measured = measure(image, settings, Some((output, sha1)));
    let load_failed = matches!(
        measured.normal.status,
        Status::LoadError | Status::NeedsBoardProfile
    );
    let scripted = !load_failed
        && settings
            .script
            .iter()
            .any(|change| change.field < settings.fields && change.buttons != 0);
    let idle = if scripted {
        Idle::from_normal(&measure(image, settings, None))
    } else {
        Idle::from_normal(&measured)
    };
    if load_failed {
        measured.strict.status = measured.normal.status;
    } else {
        run_pass(&mut measured.strict, |pass| strict(image, settings, pass));
    }
    measured.class = measured.classify();
    MdReport {
        input_sensitive: scripted && idle.clears_tail(&measured),
        recent_inputs: recent_inputs(&settings.script, &measured),
        environment: environment(sha1),
        measured,
        idle,
        scripted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture_run() -> Report {
        let mut report = Report::default();
        report.normal.fields = 2700;
        report.first_picture_field = Some(47);
        report.last_picture_field = Some(2700);
        report
    }

    #[test]
    fn idle_picture_survives_scripted_black_and_stuck_tails() {
        let idle = Idle::from_normal(&picture_run());
        let mut script = picture_run();
        script.last_picture_field = Some(1214);
        script.black = true;
        assert_eq!(script.classify(), "black");
        assert!(idle.clears_tail(&script));
        script.black = false;
        script.last_picture_field = Some(2700);
        script.stuck = true;
        assert_eq!(script.classify(), "stuck");
        assert!(idle.clears_tail(&script));
        assert_eq!(idle.class, "ok");
        assert_eq!(idle.last_picture_field, Some(2700));
    }

    #[test]
    fn matching_or_inconclusive_controls_do_not_clear_a_tail() {
        let mut script = picture_run();
        script.stuck = true;
        let mut control = picture_run();
        control.stuck = true;
        assert!(!Idle::from_normal(&control).clears_tail(&script));
        control.stuck = false;
        control.black = true;
        assert!(!Idle::from_normal(&control).clears_tail(&script));
        control.black = false;
        control.normal.status = Status::Stopped;
        assert!(!Idle::from_normal(&control).clears_tail(&script));
        control.normal.status = Status::Completed;
        control.normal.fields -= 1;
        assert!(!Idle::from_normal(&control).clears_tail(&script));
        let short = Idle::from_normal(&Report::default());
        assert_eq!(short.class, "no_picture_yet");
        assert!(!short.clears_tail(&script));
    }

    #[test]
    fn input_context_straddles_last_picture_and_excludes_future_changes() {
        let mut report = picture_run();
        report.last_picture_field = Some(10);
        let script: Vec<_> = (0..20)
            .map(|field| Change {
                field,
                port: 1,
                buttons: 64,
            })
            .collect();
        assert_eq!(recent_inputs(&script, &report), script[4..16]);
        report.normal.fields = 11;
        assert_eq!(recent_inputs(&script, &report), script[4..11]);
        assert!(recent_inputs(&[], &report).is_empty());
    }

    #[test]
    fn environment_is_metadata_for_exact_payloads_only() {
        assert_eq!(
            environment("ec2eef751bc8515bc99293d96f833270916c9af7"),
            Some("exercise_peripheral")
        );
        assert_eq!(
            environment("9558af3bc8ebc70b83e2f3d0fc9e6df9d33e8389"),
            Some("receiver_service")
        );
        assert_eq!(
            environment("a3db8661e160e07b09bca03ba0d20ba4e80a4c59"),
            None
        );
    }
}
