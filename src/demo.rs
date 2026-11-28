//! A small sample repository, made on first start when no repository is open, so
//! the app always has history, branches, a stash and uncommitted changes to show.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub fn demo_path() -> PathBuf {
    std::env::temp_dir().join("merge-craft-demo").join("weather-station")
}

fn git(dir: &Path, args: &[&str], when: i64, who: (&str, &str)) {
    let date = format!("{when} +0000");
    let _ = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false", "-c", "init.defaultBranch=main"])
        .args(args)
        .env("GIT_AUTHOR_NAME", who.0)
        .env("GIT_AUTHOR_EMAIL", who.1)
        .env("GIT_COMMITTER_NAME", who.0)
        .env("GIT_COMMITTER_EMAIL", who.1)
        .env("GIT_AUTHOR_DATE", &date)
        .env("GIT_COMMITTER_DATE", &date)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn write(dir: &Path, name: &str, text: &str) {
    let p = dir.join(name);
    if let Some(parent) = p.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(p, text);
}

/// Creates the sample repository if it isn't there yet. Returns its folder.
pub fn ensure_demo() -> Option<PathBuf> {
    let dir = demo_path();
    if dir.join(".git").exists() {
        // macOS clears files nobody has touched for three days out of the temp folder, which
        // can leave a broken sample behind: rebuild it then (the damaged copy is set aside).
        let works = std::process::Command::new("git").arg("-C").arg(&dir).args(["rev-parse", "--verify", "-q", "HEAD"]).output().is_ok_and(|o| o.status.success());
        if works {
            return Some(dir);
        }
        let aside = dir.with_file_name(format!("weather-station-damaged-{}", crate::git::now()));
        std::fs::rename(&dir, aside).ok()?;
    }
    std::fs::create_dir_all(&dir).ok()?;
    let alex = ("Alex Rivera", "alex@example.com");
    let sam = ("Sam Chen", "sam@example.com");
    let jo = ("Jo Park", "jo@example.com");
    // Anchor the history a few days before now so dates read naturally.
    let base = crate::git::now() - 86400 * 9;
    let h = 3600;

    git(&dir, &["init", "-q", "-b", "main"], base, alex);
    write(&dir, "README.md", "# Weather Station\n\nReads sensors and prints a daily report.\n");
    write(&dir, "src/main.py", MAIN_V1);
    write(&dir, "src/sensors.py", SENSORS_V1);
    git(&dir, &["add", "-A"], base, alex);
    git(&dir, &["commit", "-q", "-m", "Initial commit"], base, alex);

    write(&dir, "src/report.py", REPORT_V1);
    git(&dir, &["add", "-A"], base + 5 * h, alex);
    git(&dir, &["commit", "-q", "-m", "Add daily report formatter"], base + 5 * h, alex);

    write(&dir, "src/sensors.py", SENSORS_V2);
    git(&dir, &["commit", "-qam", "Read humidity alongside temperature"], base + 26 * h, sam);
    git(&dir, &["tag", "-a", "v1.0", "-m", "First release"], base + 27 * h, sam);

    // A feature branch that gets merged back.
    git(&dir, &["checkout", "-q", "-b", "feature/alerts"], base + 30 * h, jo);
    write(&dir, "src/alerts.py", ALERTS_V1);
    git(&dir, &["add", "-A"], base + 31 * h, jo);
    git(&dir, &["commit", "-q", "-m", "Add frost and heat alerts"], base + 31 * h, jo);
    write(&dir, "src/main.py", MAIN_V2);
    git(&dir, &["commit", "-qam", "Wire alerts into the main loop"], base + 50 * h, jo);

    git(&dir, &["checkout", "-q", "main"], base + 52 * h, alex);
    write(&dir, "README.md", "# Weather Station\n\nReads sensors and prints a daily report.\n\n## Running\n\n    python3 src/main.py\n");
    git(&dir, &["commit", "-qam", "Document how to run the station"], base + 53 * h, alex);
    git(&dir, &["merge", "-q", "--no-ff", "feature/alerts", "-m", "Merge branch 'feature/alerts'"], base + 74 * h, alex);

    // A branch still in progress.
    git(&dir, &["checkout", "-q", "-b", "fix/rounding"], base + 96 * h, sam);
    write(&dir, "src/report.py", REPORT_V2);
    git(&dir, &["commit", "-qam", "Round temperatures to one decimal place"], base + 97 * h, sam);
    git(&dir, &["checkout", "-q", "main"], base + 120 * h, alex);

    write(&dir, "src/sensors.py", SENSORS_V3);
    git(&dir, &["commit", "-qam", "Retry a sensor read once before giving up"], base + 140 * h, alex);
    write(&dir, "src/main.py", MAIN_V3);
    git(&dir, &["commit", "-qam", "Log the time of each reading"], base + 170 * h, sam);

    // A stash.
    write(&dir, "README.md", "# Weather Station\n\nReads sensors and prints a daily report.\n\n## Running\n\n    python3 src/main.py --interval 60\n");
    git(&dir, &["stash", "push", "-q", "-m", "Try a configurable interval"], base + 180 * h, alex);

    // Uncommitted work: one staged change, one unstaged change, one new file.
    write(&dir, "src/report.py", REPORT_V3);
    git(&dir, &["add", "src/report.py"], base + 200 * h, alex);
    write(&dir, "src/alerts.py", ALERTS_V2);
    write(&dir, "src/units.py", UNITS);
    Some(dir)
}

const MAIN_V1: &str = "from sensors import read_temperature\n\n\ndef main():\n    t = read_temperature()\n    print(f\"Temperature: {t} C\")\n\n\nif __name__ == \"__main__\":\n    main()\n";
const MAIN_V2: &str = "from sensors import read_temperature\nfrom alerts import check_alerts\n\n\ndef main():\n    t = read_temperature()\n    print(f\"Temperature: {t} C\")\n    for alert in check_alerts(t):\n        print(alert)\n\n\nif __name__ == \"__main__\":\n    main()\n";
const MAIN_V3: &str = "import time\n\nfrom sensors import read_temperature\nfrom alerts import check_alerts\n\n\ndef main():\n    t = read_temperature()\n    stamp = time.strftime(\"%H:%M\")\n    print(f\"[{stamp}] Temperature: {t} C\")\n    for alert in check_alerts(t):\n        print(alert)\n\n\nif __name__ == \"__main__\":\n    main()\n";
const SENSORS_V1: &str = "import random\n\n\ndef read_temperature():\n    \"\"\"Read the outdoor sensor (simulated).\"\"\"\n    return 12.0 + random.random() * 10\n";
const SENSORS_V2: &str = "import random\n\n\ndef read_temperature():\n    \"\"\"Read the outdoor sensor (simulated).\"\"\"\n    return 12.0 + random.random() * 10\n\n\ndef read_humidity():\n    \"\"\"Relative humidity in percent (simulated).\"\"\"\n    return 40 + random.random() * 30\n";
const SENSORS_V3: &str = "import random\n\n\ndef _read(sensor):\n    for attempt in range(2):\n        value = sensor()\n        if value is not None:\n            return value\n    raise IOError(\"sensor did not answer\")\n\n\ndef read_temperature():\n    \"\"\"Read the outdoor sensor (simulated).\"\"\"\n    return _read(lambda: 12.0 + random.random() * 10)\n\n\ndef read_humidity():\n    \"\"\"Relative humidity in percent (simulated).\"\"\"\n    return _read(lambda: 40 + random.random() * 30)\n";
const REPORT_V1: &str = "def format_report(readings):\n    lines = [\"Daily report\", \"============\"]\n    for name, value in readings.items():\n        lines.append(f\"{name}: {value}\")\n    return \"\\n\".join(lines)\n";
const REPORT_V2: &str = "def format_report(readings):\n    lines = [\"Daily report\", \"============\"]\n    for name, value in readings.items():\n        lines.append(f\"{name}: {value:.1f}\")\n    return \"\\n\".join(lines)\n";
const REPORT_V3: &str = "def format_report(readings, title=\"Daily report\"):\n    lines = [title, \"=\" * len(title)]\n    for name, value in sorted(readings.items()):\n        lines.append(f\"{name}: {value}\")\n    return \"\\n\".join(lines)\n";
const ALERTS_V1: &str = "FROST = 0.0\nHEAT = 30.0\n\n\ndef check_alerts(temperature):\n    alerts = []\n    if temperature <= FROST:\n        alerts.append(\"Frost warning\")\n    if temperature >= HEAT:\n        alerts.append(\"Heat warning\")\n    return alerts\n";
const ALERTS_V2: &str = "FROST = 0.0\nHEAT = 32.0\nWIND = 60.0\n\n\ndef check_alerts(temperature, wind=0.0):\n    alerts = []\n    if temperature <= FROST:\n        alerts.append(\"Frost warning\")\n    if temperature >= HEAT:\n        alerts.append(\"Heat warning\")\n    if wind >= WIND:\n        alerts.append(\"Strong wind warning\")\n    return alerts\n";
const UNITS: &str = "def c_to_f(celsius):\n    return celsius * 9 / 5 + 32\n\n\ndef kmh_to_mph(kmh):\n    return kmh / 1.609\n";
