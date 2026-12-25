use crate::timing::Sample;
pub fn print(s: &[Sample], hz: i64) {
    for (i, key) in ["LX", "LY", "RX", "RY"].iter().enumerate() {
        let values = s.iter().map(|v| v.axis[i]);
        let avg = values.clone().map(f64::from).sum::<f64>() / s.len() as f64;
        println!(
            "{key} {}..{} avg {avg:.2}",
            values.clone().min().unwrap(),
            values.max().unwrap()
        );
    }
    for segment in 0..6 {
        let mut lo = [255u8; 4];
        let mut hi = [0u8; 4];
        for a in s
            .iter()
            .filter(|a| (a.tick - s[0].tick) / (hz * 10) == segment)
        {
            for i in 0..4 {
                lo[i] = lo[i].min(a.axis[i]);
                hi[i] = hi[i].max(a.axis[i]);
            }
        }
        if lo[0] <= hi[0] {
            println!("{}s min={lo:?} max={hi:?}", 10 * segment);
        }
    }
}
