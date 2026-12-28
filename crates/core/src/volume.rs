//! The volume of an output while ztt records, and how to put it back.

/// Of each channel, where 65536 is 100 %.
pub type Levels = Vec<u32>;

/// Four times as loud as it should ever be.
const LOUDEST: u32 = 4 * 65536;
/// Less than one press of a volume key, as the numbers can change a little on the way.
const ROUNDING: u32 = 1300;

/// An output that is turned down.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dimmed {
    /// The name of a PulseAudio sink.
    pub output: String,
    pub before: Levels,
    pub during: Levels,
}

impl Dimmed {
    /// Nothing if that would not change it.
    pub fn new(output: &str, before: Levels, percent: u32) -> Option<Self> {
        let lower = |level: &u32| (u64::from(*level) * u64::from(percent.min(100)) / 100) as u32;
        let during = before.iter().map(lower).collect();
        (during != before).then(|| Self {
            output: output.into(),
            before,
            during,
        })
    }

    /// What the output made of it, as some only have a few steps.
    pub fn settle(&mut self, now: Levels) {
        // Otherwise the sound server has not noticed yet.
        if now != self.before {
            self.during = now;
        }
    }

    /// Whether nobody else has changed it since.
    pub fn is_ours(&self, now: &[u32]) -> bool {
        // Then it is right already, or the sound server is late again.
        if now == self.before {
            return true;
        }
        let is_close = |(now, during): (&u32, &u32)| now.abs_diff(*during) <= ROUNDING;
        now.len() == self.during.len() && now.iter().zip(&self.during).all(is_close)
    }

    /// For a daemon that comes after a crash.
    pub fn to_line(&self) -> String {
        let [before, during] = [&self.before, &self.during].map(|it| write(it).join(" "));
        format!("{}\t{before}\t{during}\n", self.output)
    }

    pub fn from_line(line: &str) -> Option<Self> {
        let mut parts = line.split('\t');
        let (output, before, during) = (parts.next()?, parts.next()?, parts.next()?);
        let level = |level: &str| level.parse().ok().filter(|it| *it <= LOUDEST);
        let read = |levels: &str| levels.split(' ').map(level).collect::<Option<Levels>>();
        let (before, during) = (read(before)?, read(during)?);
        let is_whole = is_output(output) && before.len() == during.len();
        (is_whole && parts.next().is_none()).then(|| Self {
            output: output.into(),
            before,
            during,
        })
    }
}

/// As arguments of `pactl`.
pub fn write(levels: &[u32]) -> Vec<String> {
    levels.iter().map(u32::to_string).collect()
}

/// Whether this can be the name of an output, and is no option of `pactl`.
pub fn is_output(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['-', '@'])
        && !name.contains(|c: char| c.is_whitespace() || c.is_control())
}

/// From what `pactl get-sink-volume` prints, such as `front-left: 32768 /  50% / -18.06 dB`.
pub fn read(printed: &str) -> Option<Levels> {
    let words: Vec<&str> = printed.split_whitespace().collect();
    let levels = words.windows(3).filter(|it| it[1] == "/");
    let levels = levels.filter(|it| it[2].ends_with('%'));
    let levels: Option<Levels> = levels.map(|it| it[0].parse().ok()).collect();
    levels.filter(|it| !it.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRINTED: &str = "Volume: front-left: 65536 / 100% / 0.00 dB,   \
        front-right: 32768 /  50% / -18.06 dB\n        balance -0.50\n";

    #[test]
    fn reads_every_channel() {
        assert_eq!(read(PRINTED), Some(vec![65536, 32768]));
        let silent = "Volume: mono: 0 /   0% / -inf dB\n        balance 0.00";
        assert_eq!(read(silent), Some(vec![0]));
        for wrong in [
            "",
            "Volume: (invalid)",
            "a: x / 5% / 1 dB",
            "a: -1 / 5% / 1 dB",
        ] {
            assert_eq!(read(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn keeps_the_balance() {
        let dimmed = Dimmed::new("speakers", vec![60000, 30000], 30).unwrap();
        assert_eq!(dimmed.during, [18000, 9000]);
        assert_eq!(Dimmed::new("speakers", vec![60000], 100), None);
        assert_eq!(Dimmed::new("speakers", vec![0, 0], 30), None);
    }

    #[test]
    fn knows_when_somebody_else_changed_it() {
        let dimmed = Dimmed::new("speakers", vec![60000, 30000], 30).unwrap();
        assert!(dimmed.is_ours(&[18000, 9000]));
        assert!(dimmed.is_ours(&[18400, 8800]));
        // 5 %, as with a volume key.
        assert!(!dimmed.is_ours(&[21277, 12277]));
        assert!(!dimmed.is_ours(&[18000]));
        assert!(!dimmed.is_ours(&[40000, 20000]));
        assert!(dimmed.is_ours(&[60000, 30000]));
    }

    #[test]
    fn accepts_what_the_output_made_of_it() {
        let mut dimmed = Dimmed::new("speakers", vec![60000, 30000], 30).unwrap();
        dimmed.settle(vec![60000, 30000]);
        assert_eq!(dimmed.during, [18000, 9000]);
        dimmed.settle(vec![16384, 8192]);
        assert!(dimmed.is_ours(&[16384, 8192]));
    }

    #[test]
    fn comes_back_from_its_line() {
        let dimmed = Dimmed::new("alsa_output.usb-a.stereo", vec![60000, 30000], 0).unwrap();
        assert_eq!(Dimmed::from_line(dimmed.to_line().trim_end()), Some(dimmed));
        for damaged in [
            "",
            "speakers",
            "speakers\t1",
            "speakers\t1 2\t1",
            "speakers\t1\tx",
            "speakers\t1\t",
            "speakers\t1\t1\t1",
            "speakers\t2147483647\t1",
            "--help\t1\t1",
            "\t1\t1",
        ] {
            assert_eq!(Dimmed::from_line(damaged), None, "{damaged}");
        }
    }
}
