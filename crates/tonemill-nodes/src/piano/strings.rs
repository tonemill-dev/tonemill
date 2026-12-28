//! The keys: their strings, the hammer, and what the soundboard makes of them.

use std::f64::consts::{PI, TAU};
use std::sync::Arc;

use tonemill_core::{Sample, SampleRate, math};

use super::board::{Bank, Board, Crossing, Tone, share, turn};
use super::four::Four;
use super::grand;
use super::point::Point;
use crate::tools::{TIMES, number};

/// Cents in a factor of e.
const CENTS: f64 = 1_731.234;
/// The lowest and the highest key. Notes beyond them are played as if on strings of these.
const KEYS: [f64; 2] = [21.0, 108.0];
/// The most partials of a note, and the most tones that they are made of. The string has as many ways
/// to move under the hammer.
pub(super) const PARTIALS: usize = 64;
pub(super) const TONES: usize = 3 * PARTIALS;
/// Ways to move that are computed side by side.
const LANES: usize = 8;
/// How hard a stroke can be: the lowest and the highest of the logarithm, and how many between them are
/// computed for each key. A hammer that is slower than the lowest falls back before it gets to the
/// string, so softer notes are quieter only. If it went lower, the softest high notes would be a thump
/// without a tone.
const STROKES: [f64; 2] = [-4.6, 2.6];
const ROWS: usize = 7;

/// How stiff the strings of a key are, so many octaves above the C in the middle: the plain part and the
/// wound one.
fn stiffness(octaves: f64) -> [f64; 2] {
    [
        grand::STIFFNESS * math::exp2(grand::STIFFNESS_RISES * octaves),
        grand::WOUND_STIFFNESS * math::exp2(-grand::WOUND_STIFFNESS_FALLS * octaves),
    ]
}

/// By how many semitones a pitch moves if each octave is wider by some.
pub(super) fn wider(pitch: f64, semitones: f64) -> f64 {
    semitones * (pitch - 69.0) / 12.0
}

/// How many semitones a tuner sets a key above equal temperament.
///
/// An octave is clean if a partial of the lower key meets one of the upper key. As stiff strings have
/// partials that are too high, it has to be a little too wide. A curve whose steps are that wide is a
/// multiple of the stiffness, if this grows by the same factor in each octave.
fn stretch(octaves: f64) -> f64 {
    // Partial 2k of the lower key is too high by a share of (2k)²/2 of its stiffness, and partial k of
    // the upper one by k²/2 of its own.
    let curve = |octaves: f64| -> f64 {
        let [plain, wound] = stiffness(octaves);
        let steps = [
            (plain, grand::STIFFNESS_RISES, grand::TREBLE_OCTAVES),
            (wound, -grand::WOUND_STIFFNESS_FALLS, grand::BASS_OCTAVES),
        ];
        steps
            .map(|(stiffness, rises, partial)| {
                let grows = math::exp2(rises);
                let square = partial * partial / 2.0;
                let step = square * (4.0 - grows) / (grows - 1.0) + 0.5;
                CENTS * stiffness * step
            })
            .into_iter()
            .sum()
    };
    let cents = curve(octaves) - curve(grand::TUNED_FROM);
    math::clamp(cents, -grand::MOST_STRETCH, grand::MOST_STRETCH) / 100.0
}

/// How much stiffer the felt gets when it is pressed.
fn felt_bends(octaves: f64) -> f64 {
    grand::FELT_BENDS + grand::FELT_BENDS_RISES * octaves
}

/// One of the tones that a partial is made of.
#[derive(Debug, Clone, Copy)]
pub(super) struct Part {
    /// The partial, counted from 0.
    pub(super) partial: usize,
    /// Its pitch as a multiple of that of the note.
    pub(super) ratio: f64,
    /// How often in a second it falls to 37%.
    pub(super) loss: f64,
    /// Its level and phase against the whole partial.
    share: Point,
}

/// What one stroke of the hammer does.
#[derive(Debug)]
struct Row<S> {
    /// The force at the bridge until the hammer has left the string for good.
    onset: Box<[S]>,
    /// Its push that goes through key and frame.
    knock: Box<[S]>,
    /// The partials at the end of the onset, across and up.
    partials: Box<[[S; 2]]>,
    /// How loud it is as a power, and with the next row.
    power: [f64; 2],
    /// How far it leans to the right by itself, at first and when the attack is over.
    leans: [f64; 2],
}

/// A key, with all that does not depend on how it is struck, and strokes of some strengths.
#[derive(Debug)]
pub(super) struct Key<S> {
    /// How many octaves it is above the C in the middle.
    octaves: f64,
    /// Semitones above equal temperament.
    pub(super) stretch: f64,
    pub(super) parts: Box<[Part]>,
    rows: Box<[Row<S>]>,
}

/// A stroke at a strength between two rows.
#[derive(Debug, Clone, Copy)]
pub(super) struct Stroke {
    row: usize,
    /// The shares of the row and the next one, with the level of the note in them.
    shares: [f64; 2],
    /// How far the note leans to the right by itself, at first and when the attack is over.
    pub(super) leans: [f64; 2],
}

/// All keys of the piano and its soundboard, for a sample rate.
#[derive(Debug)]
pub(super) struct Grand<S> {
    keys: Box<[Key<S>]>,
    pub(super) bank: Bank<S, 2>,
}

impl<S: Sample> Grand<S> {
    pub(super) fn new(rate: SampleRate) -> Self {
        let board = Board::new(rate);
        let [lowest, highest] = KEYS;
        let count = std::iter::successors(Some(lowest), |key| Some(key + 1.0));
        let keys = count.take_while(|key| *key <= highest);
        let bank = board.bank();
        let key = |key| {
            let mut key = Key::new(key, &board, rate);
            key.lean_at_first(&bank, rate);
            key
        };
        Self {
            keys: keys.map(key).collect(),
            bank,
        }
    }

    /// The number of the key that is nearest to a pitch in semitones.
    pub(super) fn nearest(pitch: f64) -> usize {
        let [lowest, highest] = KEYS;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "it is the number of a key"
        )]
        let place = (math::clamp(pitch, lowest, highest) - lowest).round() as usize;
        place
    }

    pub(super) fn key(&self, place: usize) -> &Key<S> {
        &self.keys[place]
    }
}

/// The strings that ring along, those with dampers and those without.
#[derive(Debug)]
pub(super) struct Along {
    /// Their pitches in semitones and their losses.
    strings: Vec<(f64, f64)>,
    damped: usize,
}

impl Along {
    /// The lowest string that has something in common with what is played, as a number of MIDI, and the
    /// highest one.
    const REACH: std::ops::RangeInclusive<u8> = 33..=102;

    pub(super) fn new() -> Self {
        let mut strings = Vec::new();
        let mut damped = 0;
        // Each pitch is that of a string, and of overtones of lower ones: here the third partial.
        for key in Self::REACH {
            let place = f64::from(key);
            let octaves = (place - 60.0) / 12.0;
            let loss = grand::ALONG_LOSS * math::exp2(grand::ALONG_LOSS_RISES * octaves);
            let lower = octaves - 19.0 / 12.0;
            strings.push((place + stretch(octaves), loss));
            strings.push((place - 0.02 + stretch(lower), loss * 1.2));
            if place < grand::UNDAMPED_FROM {
                damped = strings.len();
            }
        }
        Self { strings, damped }
    }

    /// The turns with each sample of those with dampers, or of those without.
    pub(super) fn turns(
        &self,
        which: usize,
        tuning: f64,
        stretch: f64,
        rate: SampleRate,
    ) -> impl Iterator<Item = Point> {
        let (damped, open) = self.strings.split_at(self.damped);
        [damped, open][which].iter().map(move |(pitch, loss)| {
            turn(hertz(pitch + tuning + wider(*pitch, stretch)), *loss, rate)
        })
    }

    pub(super) fn banks<S: Sample>(&self, rate: SampleRate) -> [Bank<S, 1>; 2] {
        // The same at each rate, as a sound moves them with each of its samples.
        let gain = math::db_to_gain(grand::ALONG) / f64::from(rate.hz());
        [0, 1].map(|which| {
            let turns = self.turns(which, 0.0, 0.0, rate);
            let tones = (0_u32..).zip(turns).map(|(index, turn)| Tone {
                turn,
                gains: [gain, gain * (share(u64::from(index), 20) - 0.5)],
            });
            Bank::new(&tones.collect::<Vec<_>>())
        })
    }
}

/// The frequency of a pitch in semitones.
pub(super) fn hertz(pitch: f64) -> f64 {
    440.0 * math::semitones_to_ratio(pitch - 69.0)
}

/// How hard a stroke is, for a velocity and a hardness from 0 to 1, as the logarithm of how stiff the
/// felt is when it hits.
///
/// Felt that is stiffer, and felt that is hit faster, do the same but for the level: a string moves twice
/// as far if it is pushed twice as hard.
fn stroke(octaves: f64, velocity: f64, hardness: f64) -> f64 {
    let [least, most] = STROKES;
    let slower = grand::SPEED_BENDS * math::ln(math::max(velocity, 1e-3));
    let soft = (1.0 - velocity) * (1.0 - velocity);
    let hard = (felt_bends(octaves) - 1.0) * slower - grand::MUTED * soft * soft
        + grand::HARDNESS * (hardness - 0.5);
    math::clamp(hard, least, most)
}

/// A partial of a key.
struct Partial {
    hertz: f64,
    /// How much of it the place of the hammer lets through.
    struck: f64,
    /// How strong the force is with which it pulls at the bridge, against the string.
    force: f64,
    /// Its level in the middle against that force, at first and when the attack is over, and for an ear
    /// while it judges how loud a note is.
    levels: [f64; 2],
    heard: f64,
    /// How far it leans to the right.
    lean: f64,
}

impl<S: Sample> Key<S> {
    fn new(key: f64, board: &Board, rate: SampleRate) -> Self {
        let octaves = (key - 60.0) / 12.0;
        let stretch = stretch(octaves);
        let first = hertz(key + stretch);
        let stiffness: f64 = stiffness(octaves).into_iter().sum();
        let ratio = |partial: usize| {
            let number = number(partial + 1);
            number * ((1.0 + stiffness * number * number) / (1.0 + stiffness)).sqrt()
        };
        let past = math::max(octaves - grand::PLACE_FALLS_FROM, 0.0);
        let place = grand::PLACE - grand::PLACE_FALLS * past;
        let mut partials: Vec<_> = (0..PARTIALS)
            .map(|partial| {
                let hertz = ratio(partial) * first;
                Partial::new(partial, hertz, first, place, board, rate)
            })
            .collect();
        let mut all = Vec::new();
        let sounding = partials
            .iter_mut()
            .take_while(|partial| partial.force != 0.0);
        for (index, partial) in sounding.enumerate() {
            let parts = parts(key, index, partial.hertz, first, board);
            partial.heard *= kept(&parts, first, [0.0, JUDGED]);
            partial.levels[1] *= kept(&parts, first, [0.1, 0.8]);
            all.extend(parts);
        }
        let rows = strike::<S>(octaves, first, &partials, rate);
        // Those that are computed side by side should be over at about the same time.
        let level = |part: &Part| {
            let [across, up]: [f64; 2] = rows[ROWS / 2].partials[part.partial].map(S::into);
            part.share.level() * (across * across + up * up).sqrt()
        };
        let strongest = all.iter().map(level).fold(0.0, math::max);
        let lasts = |part: &Part| math::ln(HEARD * level(part) / strongest) / part.loss;
        all.sort_by(|one, other| lasts(other).total_cmp(&lasts(one)));
        Self {
            octaves,
            stretch,
            parts: all.into(),
            rows,
        }
    }

    /// Finds out how far its attack leans. The soundboard has to build up first, and until then a note
    /// is somewhere else than where it rings, by another way for each key. So this listens to it.
    fn lean_at_first(&mut self, bank: &Bank<S, 2>, rate: SampleRate) {
        // Soft strikes have few partials, so they lean in their own way. From the middle on, more of them
        // changes little.
        const MIDDLE: usize = ROWS / 2;
        let [soft, usual] = [0, MIDDLE].map(|row| {
            let row = &self.rows[row];
            self.leans_at_first(row, bank, rate) - row.leans[0]
        });
        for (index, row) in self.rows.iter_mut().enumerate() {
            let share = math::min(number(index) / number(MIDDLE), 1.0);
            row.leans[0] += soft + share * (usual - soft);
        }
    }

    /// How far the attack of a stroke leans.
    fn leans_at_first(&self, row: &Row<S>, bank: &Bank<S, 2>, rate: SampleRate) -> f64 {
        /// The seconds that count as the attack.
        const ATTACK: f64 = 0.06;
        /// Higher partials do not move a note.
        const COUNT: usize = 16;

        let samples = samples(ATTACK, rate);
        let mut force = vec![S::ZERO; samples];
        for wave in [&row.onset, &row.knock] {
            for (sample, wave) in force.iter_mut().zip(wave) {
                *sample += *wave;
            }
        }
        for part in self.parts.iter().filter(|part| part.partial < COUNT) {
            let [across, up]: [f64; 2] = row.partials[part.partial].map(S::into);
            let turn = turn(part.ratio * hertz(self.pitch()), part.loss, rate);
            let mut place = Point { across, up }.by(part.share);
            for sample in force.iter_mut().skip(row.onset.len()) {
                *sample += S::from_f64(place.up);
                place = place.by(turn);
            }
        }
        let mut aside = vec![S::ZERO; samples];
        Crossing::new(rate).process([&mut force, &mut aside]);
        let [mut middle, mut side] = [(); 2].map(|()| vec![S::ZERO; samples]);
        bank.clone().add([&force, &aside], [&mut middle, &mut side]);
        let product = |one: &[S], other: &[S]| -> f64 {
            let products = one.iter().zip(other);
            products
                .map(|(one, other)| -> f64 { (*one * *other).into() })
                .sum()
        };
        product(&middle, &side) / product(&middle, &middle)
    }

    /// Its pitch in semitones.
    fn pitch(&self) -> f64 {
        60.0 + 12.0 * self.octaves + self.stretch
    }

    /// How a stroke comes out, for a velocity and a hardness from 0 to 1.
    pub(super) fn stroke(&self, velocity: f64, hardness: f64) -> Stroke {
        let [least, most] = STROKES;
        let place = (stroke(self.octaves, velocity, hardness) - least) / (most - least);
        let place = place * number(ROWS - 1);
        let row = (0..ROWS - 2).filter(|row| number(row + 1) <= place).count();
        let next = place - number(row);
        let one = 1.0 - next;
        let [this, other] = [&self.rows[row], &self.rows[row + 1]];
        let power = one * one * this.power[0]
            + 2.0 * one * next * this.power[1]
            + next * next * other.power[0];
        let low = grand::BASS_RISES * math::min(self.octaves, 0.0);
        let high = grand::TREBLE_FALLS * math::max(self.octaves, 0.0);
        let loud =
            grand::LOUD * math::db_to_gain(-low - high) * math::powf(velocity, grand::DYNAMICS);
        let gain = loud * (2.0 / power).sqrt();
        Stroke {
            row,
            shares: [gain * one, gain * next],
            leans: [0, 1].map(|when| one * this.leans[when] + next * other.leans[when]),
        }
    }

    /// How many samples a stroke takes before the strings ring by themselves, and until its knock is over.
    pub(super) fn lasts(&self) -> [usize; 2] {
        [self.rows[0].onset.len(), self.rows[0].knock.len()]
    }

    /// Adds samples of the onset of a stroke from the one with this number on.
    pub(super) fn add_onset(&self, stroke: &Stroke, from: usize, knock: f64, sound: &mut [S]) {
        for (row, share) in self.rows[stroke.row..].iter().zip(stroke.shares) {
            let add = |sound: &mut [S], wave: &[S], gain: f64| {
                let gain = S::from_f64(gain);
                let wave = wave.get(from..).unwrap_or_default();
                for (sample, wave) in sound.iter_mut().zip(wave) {
                    *sample += gain * *wave;
                }
            };
            add(sound, &row.onset, share);
            add(sound, &row.knock, share * knock);
        }
    }

    /// The level and phase with which one of its parts goes on after the onset.
    pub(super) fn start(&self, stroke: &Stroke, part: &Part) -> Point {
        let [one, next] = [&self.rows[stroke.row], &self.rows[stroke.row + 1]];
        let point = |row: &Row<S>, share: f64| {
            let [across, up] = row.partials[part.partial];
            Point {
                across: across.into(),
                up: up.into(),
            }
            .times(share)
        };
        let whole = point(one, stroke.shares[0]).plus(point(next, stroke.shares[1]));
        whole.by(part.share)
    }

    /// How often in a second a damper lets a note fall to 37% that usually damps, and 0 for the keys that
    /// have none.
    pub(super) fn damper(&self) -> f64 {
        if self.octaves * 12.0 + 60.0 > grand::UNDAMPED_FROM {
            0.0
        } else {
            TIMES / (grand::RELEASE * math::exp2(-grand::RELEASE_FALLS * self.octaves))
        }
    }

    /// Where it is, in decibels between left and right at the full width.
    pub(super) fn place(&self) -> f64 {
        2.0 * grand::SPAN * self.octaves / ((KEYS[1] - KEYS[0]) / 12.0)
    }
}

impl Partial {
    fn new(
        partial: usize,
        hertz: f64,
        first: f64,
        place: f64,
        board: &Board,
        rate: SampleRate,
    ) -> Self {
        /// Above this in hertz nothing is left of the force of a hammer.
        const HIGHEST: f64 = 10_000.0;
        let struck = math::sin(PI * number(partial + 1) * place);
        if hertz > math::min(HIGHEST, 0.45 * f64::from(rate.hz())) {
            return Self {
                hertz,
                struck,
                force: 0.0,
                levels: [0.0; 2],
                heard: 0.0,
                lean: 0.0,
            };
        }
        let [middle, side] = board.gives(hertz);
        let dull = hertz / grand::DULL_FROM;
        let level = math::powf(hertz / first, -grand::TILT)
            / math::powf(1.0 + dull * dull, grand::DULL / 2.0)
            * math::powf(board.yields(hertz).across, grand::UNEVEN);
        let force = level / math::max(middle.level(), grand::LEFT);
        // The wave comes from the other end of the string, where each second partial is upside down.
        let way = if partial % 2 == 0 { -1.0 } else { 1.0 };
        Self {
            hertz,
            struck,
            force: way * force,
            levels: [force * middle.level(); 2],
            heard: force * middle.level() * crate::strike::heard(hertz),
            lean: side.over(middle).across,
        }
    }
}

/// The tones that a partial is made of: those of strings that swing together and drift apart, and one
/// that swings along the soundboard.
fn parts(key: f64, partial: usize, hertz: f64, first: f64, board: &Board) -> Vec<Part> {
    let octaves = (key - 60.0) / 12.0;
    let name = Grand::<f64>::nearest(key) as u64;
    let of = |what: u64| 2.0 * share(1_000 + name * 100 + partial as u64, what) - 1.0;
    let kilohertz = hertz / 1_000.0;
    let loss = grand::LOSS * math::exp2(grand::LOSS_KEYS * octaves)
        + grand::LOSS_RISES * kilohertz * kilohertz;
    let pull = |partial: usize, hertz: f64| {
        let yields = board.yields(hertz);
        let rises =
            grand::PULL_RISES * octaves + grand::PULL_PARTIALS * math::log2(number(partial + 1));
        let size = grand::PULL * math::exp2(rises) * math::powf(yields.across, grand::UNEVEN);
        Point {
            across: size,
            up: size * grand::SHIFT * math::clamp(yields.up / yields.across, -1.0, 1.0),
        }
    };
    let pulls = pull(partial, hertz);
    let part = |share: Point, own: Point| Part {
        partial,
        ratio: (hertz + own.up / TAU) / first,
        loss: loss - own.across,
        share,
    };

    let lasting = math::db_to_gain(grand::LASTING + 4.0 * of(3));
    let along = part(
        Point::ONE.times(lasting),
        Point {
            across: -2.0 * grand::LASTING_PULL * pulls.across,
            up: TAU * hertz * grand::LASTING_APART * (1.0 + 0.5 * of(4)) / CENTS,
        },
    );
    let rest = 1.0 - lasting;
    if key < grand::MORE_STRINGS_FROM[0] {
        // One string cannot drift apart from another one.
        return vec![part(Point::ONE.times(rest), pulls.times(-2.0)), along];
    }
    // Two strings that pull at one bridge. The sum of their swings falls with the pull, and turns into
    // their difference and back as they are out of tune with each other.
    let key_apart = 1.0 + 0.3 * (2.0 * share(1_000 + name * 100, 5) - 1.0);
    let apart = grand::APART * key_apart * pull(0, first).across * number(partial + 1);
    let apart = math::min(apart, 0.8 * pulls.across);
    let root = pulls
        .by(pulls)
        .minus(Point::ONE.times(apart * apart))
        .root();
    let [quick, slow] = [pulls.times(-1.0).minus(root), pulls.times(-1.0).plus(root)];
    let unequal = grand::UNEQUAL * (1.0 + 0.5 * of(5));
    let falls = pulls.times(-2.0).plus(Point {
        across: 0.0,
        up: apart * unequal,
    });
    let first_share = falls.minus(slow).over(quick.minus(slow));
    let shares = [first_share, Point::ONE.minus(first_share)];
    vec![
        part(shares[0].times(rest), quick),
        part(shares[1].times(rest), slow),
        along,
    ]
}

/// How many times as strong as the weakest tone that is heard the strongest one is.
const HEARD: f64 = 500.0;

/// The seconds in which an ear judges how loud a note is.
const JUDGED: f64 = 0.3;

/// What is left of a partial on the average between two times in seconds.
fn kept(parts: &[Part], first: f64, [from, to]: [f64; 2]) -> f64 {
    const LOOKS: usize = 12;
    let level = |look: usize| {
        let seconds = from + (to - from) * (number(look) + 0.5) / number(LOOKS);
        let left = |part: &Part| {
            let turned = Point::at(
                math::exp(-part.loss * seconds),
                (part.ratio - parts[0].ratio) * first * seconds,
            );
            part.share.by(turned)
        };
        let whole = parts.iter().map(left).fold(Point::default(), Point::plus);
        whole.level() * whole.level()
    };
    ((0..LOOKS).map(level).sum::<f64>() / number(LOOKS)).sqrt()
}

/// Lets the hammer strike a key as hard as each row says.
///
/// The hammer is a mass behind a spring of felt that gets stiffer the more it is pressed. It meets a
/// string that swings in many ways at once, and is thrown back by the waves that return from its ends.
fn strike<S: Sample>(
    octaves: f64,
    first: f64,
    partials: &[Partial],
    rate: SampleRate,
) -> Box<[Row<S>]> {
    /// Below so many steps in a second the felt cannot be followed.
    const FINE: u32 = 176_400;
    /// The seconds after which the push through the frame is over.
    const SETTLED: f64 = 0.004;

    let each = FINE.div_ceil(rate.hz()) as usize;
    let steps = f64::from(rate.hz()) * number(each);

    let key = 60.0 + 12.0 * octaves;
    let strings = 1.0
        + number(
            grand::MORE_STRINGS_FROM
                .iter()
                .filter(|from| key >= **from)
                .count(),
        );
    let mass = grand::MASS * math::exp2(-grand::MASS_FALLS * octaves) / strings;
    let free = grand::LENGTH * math::exp2(-grand::LENGTH_FALLS * octaves);
    let length = free / math::powf(1.0 + math::powf(free / grand::LONGEST, 4.0), 0.25);
    let string = grand::TENSION / (4.0 * length * first * first);
    let rises = if octaves < 0.0 {
        grand::FELT_RISES
    } else {
        grand::FELT_RISES_HIGH
    };
    let bends = felt_bends(octaves);
    let felt = grand::FELT + rises * octaves + (bends - 1.0) * math::ln(grand::SPEED);

    let mut string_ways = Ways::new(partials, string, steps);
    let mut found: Vec<(Vec<f64>, Vec<f64>, Ways)> = (0..ROWS)
        .map(|row| {
            string_ways.rest();
            let [least, most] = STROKES;
            let hard = least + (most - least) * number(row) / number(ROWS - 1);
            let hammer = Hammer {
                mass,
                felt: math::exp(felt + hard) / strings,
                bends,
            };
            let (onset, pushes) = hammer.hit(&mut string_ways, each, rate);
            (onset, pushes, string_ways.clone())
        })
        .collect();

    // All rows get as long as the longest, so that strokes between them are sums of two.
    let longest = found.iter().map(|(onset, ..)| onset.len()).max();
    let longest = longest.unwrap_or_default();
    for (onset, pushes, ways) in &mut found {
        while onset.len() < longest {
            onset.push(ways.at_bridge());
            (0..each).for_each(|_| ways.go_on(0.0));
        }
        *pushes = knock(pushes, longest + samples(SETTLED, rate), rate);
    }
    let gain = math::db_to_gain(grand::KNOCK + grand::KNOCK_RISES * octaves);
    // The knock counts as well, or it would be too loud where strings hardly sound: at the top, and most
    // of all when it is struck softly.
    let judged = JUDGED * f64::from(rate.hz()) / 2.0;
    let power = |(_, knock, ways): &(Vec<f64>, Vec<f64>, Ways),
                 (_, next_knock, next): &(Vec<f64>, Vec<f64>, Ways)| {
        let knocks = knock.iter().zip(next_knock);
        let knocks: f64 = knocks.map(|(knock, next)| knock * next).sum();
        ways.power(next, partials) + gain * gain * knocks / judged
    };
    let powers: Vec<_> = found
        .iter()
        .enumerate()
        .map(|(row, this)| [this, found.get(row + 1).unwrap_or(this)].map(|next| power(this, next)))
        .collect();
    found
        .into_iter()
        .zip(powers)
        .map(|((onset, pushes, ways), power)| Row {
            onset: onset.into_iter().map(S::from_f64).collect(),
            knock: pushes
                .into_iter()
                .map(|push| S::from_f64(gain * push))
                .collect(),
            partials: ways.ends().map(|point| point.map(S::from_f64)).collect(),
            power,
            leans: [0, 1].map(|when| ways.lean(partials, when)),
        })
        .collect()
}

/// The samples in some seconds, and a part of one more.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a small number of samples"
)]
fn samples(seconds: f64, rate: SampleRate) -> usize {
    (seconds * f64::from(rate.hz())).ceil() as usize
}

/// A hammer that flies at a speed of 1, as the level follows in proportion.
struct Hammer {
    mass: f64,
    /// How hard the felt is, and how much harder it gets the more it is pressed.
    felt: f64,
    bends: f64,
}

impl Hammer {
    /// Hits a string, and tells how that pulls at the bridge and how it pushes the hammer back, for each
    /// sample until the hammer has left. The string is computed `each` times for a sample.
    fn hit(&self, string: &mut Ways, each: usize, rate: SampleRate) -> (Vec<f64>, Vec<f64>) {
        /// No hammer stays longer, in seconds, and it has left for good when it has been away this long.
        const LONGEST: f64 = 0.015;
        const AWAY: f64 = 0.000_6;

        let steps = f64::from(rate.hz()) * number(each);
        let (mut place, mut speed) = (0.0, 1.0);
        let (mut away, mut pushes, mut onset) = (0.0, Vec::new(), Vec::new());
        while away < AWAY && pushes.len() < samples(LONGEST, rate) {
            onset.push(string.at_bridge());
            let mut push = 0.0;
            for _ in 0..each {
                let pressed = place - string.under_hammer();
                let force = if pressed > 0.0 {
                    away = 0.0;
                    self.felt * math::powf(pressed, self.bends)
                } else {
                    away += 1.0 / steps;
                    0.0
                };
                speed -= force / self.mass / steps;
                place += speed / steps;
                string.go_on(force);
                push += force;
            }
            pushes.push(push);
        }
        (onset, pushes)
    }
}

/// The push of a hammer as it gets through key and frame, which hold back what is very slow and very
/// fast.
fn knock(pushes: &[f64], samples: usize, rate: SampleRate) -> Vec<f64> {
    let [low, high] = [grand::KNOCK_FROM, grand::KNOCK_TO]
        .map(|hertz| 1.0 - math::exp(-TAU * hertz / f64::from(rate.hz())));
    let mut held = [0.0; 4];
    let mut last = 0.0;
    (0..samples)
        .map(|sample| {
            last = pushes.get(sample).copied().unwrap_or_default();
            for held in &mut held[..2] {
                *held += high * (last - *held);
                last = *held;
            }
            for held in &mut held[2..] {
                *held += low * (last - *held);
                last -= *held;
            }
            last
        })
        .collect()
}

/// The ways in which a string swings under the hammer, one for each partial.
#[derive(Debug, Clone)]
struct Ways {
    across: [f64; PARTIALS],
    up: [f64; PARTIALS],
    turn_across: [f64; PARTIALS],
    turn_up: [f64; PARTIALS],
    /// How much the hammer moves each one, how much each one moves the string under it, and how strongly
    /// each one pulls at the bridge.
    struck: [f64; PARTIALS],
    gives: [f64; PARTIALS],
    force: [f64; PARTIALS],
}

impl Ways {
    fn new(partials: &[Partial], mass: f64, steps: f64) -> Self {
        let mut ways = Self {
            across: [0.0; PARTIALS],
            up: [0.0; PARTIALS],
            turn_across: [0.0; PARTIALS],
            turn_up: [0.0; PARTIALS],
            struck: [0.0; PARTIALS],
            gives: [0.0; PARTIALS],
            force: [0.0; PARTIALS],
        };
        for (way, partial) in partials.iter().enumerate() {
            // What moves faster than the steps can follow stands still.
            if partial.hertz > 0.2 * steps {
                break;
            }
            let turn = Point::at(1.0, partial.hertz / steps);
            (ways.turn_across[way], ways.turn_up[way]) = (turn.across, turn.up);
            ways.struck[way] = partial.struck;
            ways.gives[way] = 2.0 * partial.struck / (mass * TAU * partial.hertz * steps);
            ways.force[way] = partial.force;
        }
        ways
    }

    fn rest(&mut self) {
        self.across = [0.0; PARTIALS];
        self.up = [0.0; PARTIALS];
    }

    #[inline]
    fn sum(one: &[f64; PARTIALS], other: &[f64; PARTIALS]) -> f64 {
        let mut sums = [Four::ZERO; LANES / 4];
        for (one, other) in one.chunks_exact(LANES).zip(other.chunks_exact(LANES)) {
            for (four, sum) in sums.iter_mut().enumerate() {
                let get = |all: &[f64]| Four(std::array::from_fn(|lane| all[4 * four + lane]));
                *sum += get(one) * get(other);
            }
        }
        let [one, other] = sums;
        (one + other).sum()
    }

    fn under_hammer(&self) -> f64 {
        Self::sum(&self.up, &self.gives)
    }

    fn at_bridge(&self) -> f64 {
        Self::sum(&self.up, &self.force)
    }

    /// Goes on by a step in which the hammer pushes.
    #[inline]
    fn go_on(&mut self, push: f64) {
        for way in 0..PARTIALS {
            let across = self.across[way] + push * self.struck[way];
            let up = self.up[way];
            self.across[way] = across * self.turn_across[way] - up * self.turn_up[way];
            self.up[way] = across * self.turn_up[way] + up * self.turn_across[way];
        }
    }

    /// The force of each partial at the bridge, across and up.
    fn ends(&self) -> impl Iterator<Item = [f64; 2]> {
        (0..PARTIALS).map(|way| [self.across[way], self.up[way]].map(|end| end * self.force[way]))
    }

    /// The power that is common to this stroke and another one, for an ear.
    fn power(&self, other: &Self, partials: &[Partial]) -> f64 {
        let common = |(way, partial): (usize, &Partial)| {
            let square = self.across[way] * other.across[way] + self.up[way] * other.up[way];
            square * partial.heard * partial.heard
        };
        partials.iter().enumerate().map(common).sum()
    }

    /// How far all partials together lean to the right, at first or when the attack is over.
    fn lean(&self, partials: &[Partial], when: usize) -> f64 {
        let (mut power, mut sum) = (0.0, 0.0);
        for (way, partial) in partials.iter().enumerate() {
            let square = self.across[way] * self.across[way] + self.up[way] * self.up[way];
            let here = square * partial.levels[when] * partial.levels[when];
            power += here;
            sum += here * partial.lean;
        }
        if power > 0.0 { sum / power } else { 0.0 }
    }
}

/// What all pianos of a session share.
pub(super) type Shared<S> = Arc<Grand<S>>;
