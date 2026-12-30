//! What the promises about mathematics mean: close to the exact result, the same bits everywhere,
//! and nothing surprising at the ends.

#![expect(
    clippy::approx_constant,
    clippy::unreadable_literal,
    reason = "exact results, all written the same way"
)]

use tonemill_core::{Sample, math};

struct Function {
    name: &'static str,
    single: fn(f32) -> f32,
    double: fn(f64) -> f64,
    /// How far a result may be off, in units in the last place.
    units: f64,
    /// Inputs that both types hold exactly, with the exact results rounded to `f64`. They were
    /// computed with 60 digits by mpmath 1.4.1.
    exact: &'static [(f64, f64)],
    /// The digest of the results for all of `inputs`, in `f32` and `f64`.
    digest: u64,
}

const FUNCTIONS: &[Function] = &[
    Function {
        name: "sin",
        single: math::sin,
        double: math::sin,
        units: 2.0,
        exact: &[
            (9.5367431640625e-07, 9.536743164061055e-07),
            (0.5, 0.479425538604203),
            (1.0, 0.8414709848078965),
            (3.1415927410125732, -8.742278000372475e-08),
            (-100.0, 0.5063656411097588),
            (1000000.0, -0.34999350217129294),
        ],
        digest: 0x54F4_D7C0_1C6A_2D97,
    },
    Function {
        name: "cos",
        single: math::cos,
        double: math::cos,
        units: 2.0,
        exact: &[
            (0.0009765625, 0.9999995231628797),
            (0.5, 0.8775825618903728),
            (1.5707963705062866, -4.371139000186241e-08),
            (3.0, -0.9899924966004454),
            (-100.0, 0.8623188722876839),
            (1000000.0, 0.9367521275331447),
        ],
        digest: 0x604E_3D6E_25F0_C254,
    },
    Function {
        name: "tan",
        single: math::tan,
        double: math::tan,
        units: 2.0,
        exact: &[
            (9.5367431640625e-07, 9.53674316406539e-07),
            (0.5, 0.5463024898437905),
            (1.5707963705062866, -22877332.42885646),
            (3.0, -0.1425465430742778),
            (-100.0, 0.5872139151569291),
        ],
        digest: 0x4A6D_F3E6_E567_9827,
    },
    Function {
        name: "tanh",
        single: math::tanh,
        double: math::tanh,
        units: 2.0,
        exact: &[
            (9.5367431640625e-07, 9.536743164059608e-07),
            (0.25, 0.24491866240370913),
            (0.75, 0.6351489523872873),
            (-2.0, -0.9640275800758169),
            (8.0, 0.9999997749296758),
        ],
        digest: 0xB3FA_D3D5_886A_4B8D,
    },
    Function {
        name: "exp",
        single: math::exp,
        double: math::exp,
        units: 2.0,
        exact: &[
            (9.5367431640625e-07, 1.0000009536747712),
            (-0.5, 0.6065306597126334),
            (1.0, 2.718281828459045),
            (-20.0, 2.061153622438558e-09),
            (80.0, 5.54062238439351e+34),
        ],
        digest: 0xDE15_FBE7_3068_7222,
    },
    Function {
        name: "exp2",
        single: math::exp2,
        double: math::exp2,
        units: 2.0,
        exact: &[
            (9.5367431640625e-07, 1.0000006610368821),
            (-0.25, 0.8408964152537145),
            (0.5, 1.4142135623730951),
            (10.0, 1024.0),
            (-100.75, 4.690595006181572e-31),
        ],
        digest: 0xC8ED_2926_9675_21D4,
    },
    Function {
        name: "ln",
        single: math::ln,
        double: math::ln,
        units: 2.0,
        exact: &[
            (7.888609052210118e-31, -69.31471805599453),
            (0.5, -0.6931471805599453),
            (0.9990234375, -0.0009770396478266127),
            (3.0, 1.0986122886681098),
            (1000000.0, 13.815510557964274),
        ],
        digest: 0x26A7_BD97_0AE5_0A32,
    },
    Function {
        name: "log2",
        single: math::log2,
        double: math::log2,
        units: 2.0,
        exact: &[
            (7.888609052210118e-31, -100.0),
            (0.75, -0.4150374992788438),
            (0.9990234375, -0.0014095702546713536),
            (3.0, 1.584962500721156),
            (1000000.0, 19.931568569324174),
        ],
        digest: 0xCC96_5D8B_5827_0D9E,
    },
    Function {
        name: "log10",
        single: math::log10,
        double: math::log10,
        units: 2.0,
        exact: &[
            (7.888609052210118e-31, -30.10299956639812),
            (0.5, -0.3010299956639812),
            (0.9990234375, -0.00042432292765179444),
            (2.0, 0.3010299956639812),
            (1000.0, 3.0),
        ],
        digest: 0x3AD8_20A2_6644_3F48,
    },
    Function {
        name: "db_to_gain",
        single: math::db_to_gain,
        double: math::db_to_gain,
        units: 8.0,
        exact: &[
            (-96.25, 1.539926526059492e-05),
            (-6.0, 0.5011872336272722),
            (-0.125, 0.9857119009006162),
            (3.0, 1.4125375446227544),
            (20.0, 10.0),
            (150.0, 31622776.60168379),
        ],
        digest: 0xEB31_F518_1211_A92A,
    },
    Function {
        name: "gain_to_db",
        single: math::gain_to_db,
        double: math::gain_to_db,
        units: 2.0,
        exact: &[
            (9.5367431640625e-07, -120.41199826559247),
            (0.5, -6.020599913279624),
            (0.9990234375, -0.008486458553035888),
            (2.0, 6.020599913279624),
            (10.0, 20.0),
        ],
        digest: 0x31C0_527D_CE12_4D38,
    },
    Function {
        name: "semitones_to_ratio",
        single: math::semitones_to_ratio,
        double: math::semitones_to_ratio,
        units: 8.0,
        exact: &[
            (-69.0, 0.018581361171917516),
            (-0.0078125, 0.9995488341102751),
            (0.5, 1.029302236643492),
            (1.0, 1.0594630943592953),
            (7.0, 1.4983070768766815),
            (12.0, 2.0),
            (60.25, 32.46545071800076),
        ],
        digest: 0xBE89_0549_7E1A_5DEE,
    },
    Function {
        name: "ratio_to_semitones",
        single: math::ratio_to_semitones,
        double: math::ratio_to_semitones,
        units: 2.0,
        exact: &[
            (0.0078125, -84.0),
            (0.9990234375, -0.016914843056056242),
            (1.5, 7.019550008653874),
            (2.0, 12.0),
            (1000.0, 119.58941141594505),
        ],
        digest: 0xAE13_1612_C7B8_F3E6,
    },
    Function {
        name: "abs",
        single: Sample::abs,
        double: Sample::abs,
        units: 2.0,
        exact: &[(-2.5, 2.5), (2.5, 2.5)],
        digest: 0x83D3_5AFE_3653_EEAE,
    },
    Function {
        name: "floor",
        single: Sample::floor,
        double: Sample::floor,
        units: 2.0,
        exact: &[(-2.5, -3.0), (2.5, 2.0)],
        digest: 0x0E69_6448_4A13_4473,
    },
    Function {
        name: "sqrt",
        single: Sample::sqrt,
        double: Sample::sqrt,
        units: 2.0,
        exact: &[(2.0, 1.4142135623730951), (6.25, 2.5)],
        digest: 0x331D_7849_68A7_C322,
    },
];

/// The same for `powf`, which takes two inputs.
const POWERS: &[(f64, f64, f64)] = &[
    (2.0, 0.5, 1.4142135623730951),
    (0.5, -3.25, 9.513656920021768),
    (10.0, -1.5, 0.03162277660168379),
    (0.9990234375, 1000.0, 0.37642379805672405),
    (440.0, 2.25, 886683.2860262059),
    (-2.0, 3.0, -8.0),
];
const POWERS_DIGEST: u64 = 0x0CC5_2DB5_1870_2FDB;

fn single(x: f64) -> f32 {
    Sample::from_f64(x)
}

fn assert_close(what: &str, result: f64, exact: f64, unit: f64, units: f64) {
    let error = (result - exact).abs() / (exact.abs() * unit);
    assert!(
        error < units,
        "{what} is {result} and not {exact}: {error} units"
    );
}

#[test]
fn results_are_close_to_the_exact_ones() {
    for function in FUNCTIONS {
        for &(x, exact) in function.exact {
            let what = format!("{}({x})", function.name);
            let result = (function.single)(single(x)).into();
            assert_close(&what, result, exact, f32::EPSILON.into(), function.units);
            let result = (function.double)(x);
            assert_close(&what, result, exact, f64::EPSILON, function.units);
        }
    }
    for &(base, exponent, exact) in POWERS {
        let what = format!("powf({base}, {exponent})");
        let result = math::powf(single(base), single(exponent)).into();
        assert_close(&what, result, exact, f32::EPSILON.into(), 2.0);
        let result = math::powf(base, exponent);
        assert_close(&what, result, exact, f64::EPSILON, 2.0);
    }
}

/// Numbers of both signs from a billionth to several billions, spread evenly over their exponents.
fn inputs() -> impl Iterator<Item = f64> {
    (0..20_000_u64).map(|i| {
        // Multiples of the golden ratio never repeat and leave no large gaps.
        let bits = i.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let (sign, exponent, fraction) = (bits >> 63, bits >> 57 & 63, bits << 7 >> 12);
        f64::from_bits(sign << 63 | (1023 - 30 + exponent) << 52 | fraction)
    })
}

/// FNV-1a over the bits of results.
struct Digest(u64);

impl Digest {
    fn of(results: impl Iterator<Item = (f32, f64)>) -> u64 {
        let mut digest = Self(0xCBF2_9CE4_8422_2325);
        for (single, double) in results {
            // What is not a number has no fixed bits.
            digest.add(if single.is_nan() {
                0
            } else {
                single.to_bits().into()
            });
            digest.add(if double.is_nan() { 0 } else { double.to_bits() });
        }
        digest.0
    }

    fn add(&mut self, bits: u64) {
        for byte in bits.to_le_bytes() {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3);
        }
    }
}

/// CI runs this on every platform. After an update of `libm` that is meant to change results, the
/// digests change with it.
#[test]
fn every_platform_gives_the_same_bits() {
    let mut digests = Vec::new();
    let mut expected = Vec::new();
    for function in FUNCTIONS {
        let results = inputs().map(|x| ((function.single)(single(x)), (function.double)(x)));
        digests.push(format!("{}: {:#018X}", function.name, Digest::of(results)));
        expected.push(format!("{}: {:#018X}", function.name, function.digest));
    }
    // Exponents small enough that most powers are in range.
    let results = inputs().zip(inputs().skip(1)).map(|(base, exponent)| {
        let (base, exponent) = (base.abs(), exponent % 8.0);
        let single = math::powf(single(base), single(exponent));
        (single, math::powf(base, exponent))
    });
    digests.push(format!("powf: {:#018X}", Digest::of(results)));
    expected.push(format!("powf: {POWERS_DIGEST:#018X}"));
    assert_eq!(digests, expected);
}

/// Runs a generic check in both types.
macro_rules! in_both_types {
    ($($name:ident: $check:ident;)*) => {$(
        #[test]
        fn $name() {
            $check::<f32>();
            $check::<f64>();
        }
    )*};
}

in_both_types! {
    constants_are_what_they_say: check_constants;
    functions_end_in_silence_or_infinity: check_ends;
    what_makes_no_sense_is_not_a_number: check_not_a_number;
    comparing_never_depends_on_the_platform: check_comparing;
}

fn is_nan<S: Sample>(x: S) -> bool {
    x.into().is_nan()
}

fn check_constants<S: Sample>() {
    assert_eq!(S::ZERO.into(), 0.0);
    assert_eq!(S::ONE.into(), 1.0);
    assert_eq!(math::cos(S::PI), -S::ONE);
    assert_eq!(math::cos(S::TAU), S::ONE);
}

fn check_ends<S: Sample>() {
    let infinity = S::from_f64(f64::INFINITY);
    let huge = S::from_f64(1e6);
    for power in [
        math::exp,
        math::exp2,
        math::db_to_gain,
        math::semitones_to_ratio,
    ] {
        assert_eq!(power(S::ZERO), S::ONE);
        assert_eq!(power(huge), infinity);
        assert_eq!(power(-huge), S::ZERO);
        assert_eq!(power(-infinity), S::ZERO);
    }
    for logarithm in [
        math::ln,
        math::log2,
        math::log10,
        math::gain_to_db,
        math::ratio_to_semitones,
    ] {
        assert_eq!(logarithm(S::ONE), S::ZERO);
        assert_eq!(logarithm(S::ZERO), -infinity);
        assert_eq!(logarithm(infinity), infinity);
    }
    assert_eq!(math::tanh(infinity), S::ONE);
    assert_eq!(math::tanh(-huge), -S::ONE);
    assert_eq!(math::powf(S::ZERO, S::ZERO), S::ONE);
}

fn check_not_a_number<S: Sample>() {
    let half = S::from_f64(0.5);
    for logarithm in [
        math::ln,
        math::log2,
        math::log10,
        math::gain_to_db,
        math::ratio_to_semitones,
        Sample::sqrt,
    ] {
        assert!(is_nan(logarithm(-half)));
    }
    assert!(is_nan(math::powf(-half, half)));
    for wave in [math::sin, math::cos, math::tan] {
        assert!(is_nan(wave(S::from_f64(f64::INFINITY))));
    }
}

fn check_comparing<S: Sample>() {
    let nan = S::from_f64(f64::NAN);
    let (low, high) = (-S::ONE, S::ONE);
    let bits = |x: S| x.into().to_bits();

    for (a, b) in [(low, high), (high, low)] {
        assert_eq!(math::min(a, b), low);
        assert_eq!(math::max(a, b), high);
    }
    // The second of two equal values, which shows in the sign of a zero.
    for choose in [math::min, math::max] {
        assert_eq!(bits(choose(S::ZERO, -S::ZERO)), bits(-S::ZERO));
        assert_eq!(bits(choose(-S::ZERO, S::ZERO)), bits(S::ZERO));
        assert_eq!(choose(nan, S::ONE), S::ONE);
        assert!(is_nan(choose(S::ONE, nan)));
    }

    assert_eq!(math::clamp(S::PI, low, high), high);
    assert_eq!(math::clamp(-S::PI, low, high), low);
    assert_eq!(math::clamp(S::ZERO, low, high), S::ZERO);
    // A value that equals a limit stays as it is.
    assert_eq!(bits(math::clamp(-S::ZERO, S::ZERO, high)), bits(-S::ZERO));
    assert_eq!(bits(math::clamp(-S::ZERO, low, S::ZERO)), bits(-S::ZERO));
    assert!(is_nan(math::clamp(nan, low, high)));
    // Limits the wrong way round.
    assert_eq!(math::clamp(S::ZERO, high, low), high);
}
