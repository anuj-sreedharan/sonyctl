//! AutoEq headphone-correction curves for the WH-1000XM6 equalizer.
//!
//! The built-in curves are fitted to AutoEq's published correction data
//! (<https://github.com/jaakkopasanen/AutoEq>, MIT, © Jaakko Pasanen) within
//! the headset's whole-step ±6 range; see `docs/AUTOEQ.md`.

use thiserror::Error;

/// Centre frequencies AutoEq uses for ten-band equalizers. They match the
/// headset's bands (which label the second one 63 Hz).
const FREQUENCIES: [f64; 10] = [
    31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];
const LIMIT: f64 = 6.0;

pub type Bands = [i8; 10];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Profile {
    /// Stable identifier for the command line.
    pub id: &'static str,
    pub name: &'static str,
    pub bands: Bands,
}

const fn profile(id: &'static str, name: &'static str, bands: Bands) -> Profile {
    Profile { id, name, bands }
}

pub const PROFILES: [Profile; 6] = [
    profile("harman", "Harman", [-3, -2, -3, -1, 0, 3, -1, 0, 4, -1]),
    profile(
        "harman-bass",
        "Harman, More Bass",
        [-1, -1, -2, -2, -1, 3, -1, -1, 4, -2],
    ),
    profile(
        "harman-light",
        "Harman, Less Bass",
        [-5, -5, -3, -1, 0, 3, -1, 0, 4, -1],
    ),
    profile(
        "neutral",
        "Neutral (Optimum Hi-Fi)",
        [-6, -6, -2, 0, 1, 4, 0, 1, 4, -1],
    ),
    profile(
        "harman-super-review",
        "Harman (Super Review)",
        [-6, -5, -4, -1, 3, 4, -2, 4, 4, 3],
    ),
    profile(
        "harman-average",
        "Harman (Average)",
        [-4, -4, -3, -1, 2, 4, -1, 2, 5, 1],
    ),
];

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("not an AutoEq FixedBandEQ file with ten bands from 31 Hz to 16 kHz")]
pub struct ParseError;

/// Parse an AutoEq `FixedBandEQ.txt`, rounding and clamping each gain to what
/// the headset accepts. The preamp line has no equivalent and is ignored.
pub fn parse(text: &str) -> Result<Bands, ParseError> {
    let mut bands = [None; 10];
    for line in text
        .lines()
        .filter(|l| l.trim_start().starts_with("Filter"))
    {
        let words: Vec<&str> = line.split_whitespace().collect();
        let value = |key: &str| -> Option<f64> {
            let at = words.iter().position(|w| *w == key)?;
            words.get(at + 1)?.parse().ok()
        };
        if !words.contains(&"ON") || !words.contains(&"PK") {
            return Err(ParseError);
        }
        let (hz, gain) = value("Fc").zip(value("Gain")).ok_or(ParseError)?;
        let slot = FREQUENCIES
            .iter()
            .position(|f| (hz / f - 1.0).abs() < 0.03)
            .ok_or(ParseError)?;
        if !gain.is_finite() || bands[slot].is_some() {
            return Err(ParseError);
        }
        bands[slot] = Some(gain.round().clamp(-LIMIT, LIMIT) as i8);
    }
    let mut result = [0; 10];
    for (out, band) in result.iter_mut().zip(bands) {
        *out = band.ok_or(ParseError)?;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    // AutoEq results/Kuulokenurkka/over-ear/Sony WH-1000XM6.
    const FILE: &str = "Preamp: -4.6 dB
Filter 1: ON PK Fc 31 Hz Gain -4.9 dB Q 1.41
Filter 2: ON PK Fc 62 Hz Gain -2.1 dB Q 1.41
Filter 3: ON PK Fc 125 Hz Gain -3.2 dB Q 1.41
Filter 4: ON PK Fc 250 Hz Gain -1.4 dB Q 1.41
Filter 5: ON PK Fc 500 Hz Gain -1.0 dB Q 1.41
Filter 6: ON PK Fc 1000 Hz Gain 3.4 dB Q 1.41
Filter 7: ON PK Fc 2000 Hz Gain -1.5 dB Q 1.41
Filter 8: ON PK Fc 4000 Hz Gain -0.7 dB Q 1.41
Filter 9: ON PK Fc 8000 Hz Gain 5.3 dB Q 1.41
Filter 10: ON PK Fc 16000 Hz Gain -9.8 dB Q 1.41
";

    #[test]
    fn parses_published_file_rounding_and_clamping() {
        let expected = [-5, -2, -3, -1, -1, 3, -2, -1, 5, -6];
        assert_eq!(parse(FILE), Ok(expected));
        assert_eq!(parse(&FILE.replace('\n', "\r\n")), Ok(expected));
    }

    #[test]
    fn rejects_files_that_are_not_ten_fixed_bands() {
        let missing = FILE.replace("Filter 10: ON PK Fc 16000 Hz Gain -9.8 dB Q 1.41\n", "");
        for bad in [
            "",
            "GraphicEQ: 20 -1.0; 21 -1.1",
            &missing,
            &FILE.replace("Fc 62", "Fc 125"),
            &FILE.replace("Fc 62", "Fc 80"),
            &FILE.replace("ON PK Fc 31", "ON LSC Fc 31"),
            &FILE.replace("-4.9", "NaN"),
        ] {
            assert_eq!(parse(bad), Err(ParseError), "{bad}");
        }
    }

    #[test]
    fn built_in_profiles_are_distinct_and_in_range() {
        for (i, a) in PROFILES.iter().enumerate() {
            assert!(a.bands.iter().all(|b| (-6..=6).contains(b)));
            for b in &PROFILES[i + 1..] {
                assert!(a.id != b.id && a.name != b.name && a.bands != b.bands);
            }
        }
    }
}
