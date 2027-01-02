//! The keys: their strings, the hammer, and what the soundboard makes of them.

use std::f64::consts::{PI, TAU};
use std::ops::Add;
use std::sync::Arc;

use tonemill_core::{Sample, SampleRate, math};

use super::board::{Bank, Board, Crossing, GONE, Tone, highest, turn};
use super::even::{ALWAYS, Evens};
use super::four::{Four, Points};
use super::numbers::Body;
use super::{board, numbers, uneven};
use crate::tools::{Point, TIMES, number, whole};

/// Cents in a factor of e.
const CENTS: f64 = 1_731.234;
/// The lowest and the highest key. Notes beyond them are played as if on strings of these.
const KEYS: [f64; 2] = [21.0, 108.0];
/// The most partials of a note, and the most tones that they are made of. The string has as many ways
/// to move under the hammer. With fewer the lowest notes end at a wall, which sounds muffled.
pub(super) const PARTIALS: usize = 96;
pub(super) const TONES: usize = 3 * PARTIALS;
/// A tone of a note that is so much weaker than the strongest one is left out.
pub(super) const QUIET: f64 = 2e-3;
/// How hard a stroke can be, as the logarithm of how stiff the felt is against that of the hardest one with
/// usual felt: the least and the most, and how many between them are computed for each key.
const STROKES: [f64; 2] = [-7.0, 2.6];
const ROWS: usize = 9;
/// The row of a stroke of middle strength.
const MIDDLE: usize = ROWS / 2 + 1;
/// That of a soft one.
const SOFT: usize = 2;

/// How stiff the strings of a key are, so many octaves above the C in the middle: the plain part and the
/// wound one.
fn stiffness(body: &Body, octaves: f64) -> [f64; 2] {
    [
        numbers::STIFFNESS * math::exp2(numbers::STIFFNESS_RISES * octaves),
        body.wound_stiffness * math::exp2(-body.wound_stiffness_falls * octaves),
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
fn stretch(body: &Body, octaves: f64) -> f64 {
    // Partial 2k of the lower key is too high by a share of (2k)²/2 of its stiffness, and partial k of
    // the upper one by k²/2 of its own.
    let curve = |octaves: f64| -> f64 {
        let [plain, wound] = stiffness(body, octaves);
        let steps = [
            (plain, numbers::STIFFNESS_RISES, numbers::TREBLE_OCTAVES),
            (wound, -body.wound_stiffness_falls, numbers::BASS_OCTAVES),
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
    let cents = curve(octaves) - curve(numbers::TUNED_FROM);
    math::clamp(cents, -numbers::MOST_STRETCH, numbers::MOST_STRETCH) / 100.0
}

/// How much stiffer the felt gets when it is pressed.
fn felt_bends(octaves: f64) -> f64 {
    numbers::FELT_BENDS + numbers::FELT_BENDS_RISES * octaves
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

/// What a stroke of one strength does.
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
}

/// A key, with all that does not depend on how it is struck, and strokes of some strengths.
#[derive(Debug)]
pub(super) struct Key<S> {
    body: &'static Body,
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
    /// How loud the knock is against what was computed.
    knock: f64,
    row: usize,
    /// The shares of the row and the next one, with the level of the note in them.
    shares: [f64; 2],
    /// How soft it is, from 0 in the middle to 1.
    pub(super) soft: f64,
}

/// What an ear judges a key by, in a middle stroke and in a soft one: the pitches of its partials in hertz, and their
/// levels.
pub(super) type Judged = [Vec<[f64; 2]>; 2];

/// All keys of the piano and its soundboard, for a sample rate.
#[derive(Debug)]
pub(super) struct Instrument<S> {
    pub(super) body: &'static Body,
    keys: Vec<Key<S>>,
    /// The pitch of each tone of the soundboard in hertz, and how loud it is before a place makes it uneven.
    pub(super) levels: Box<[[f64; 2]]>,
    pub(super) bank: Bank<S, 2>,
    pub(super) evens: Arc<Evens>,
}

impl<S: Sample> Instrument<S> {
    pub(super) fn new(body: &'static Body, rate: SampleRate) -> Self {
        let board = Board::new(body, rate);
        let keys = 0..=Self::nearest(KEYS[1]);
        let (keys, judged): (Vec<_>, Vec<_>) = keys.map(|key| Key::new(key, &board, rate)).unzip();
        let evens = Evens::new(&board, &judged);
        Self {
            body,
            evens: evens.into(),
            keys,
            bank: board.bank(),
            levels: board.levels().into(),
        }
    }

    /// The key that is nearest to a pitch in semitones, counted from the lowest one.
    pub(super) fn nearest(pitch: f64) -> usize {
        let [lowest, highest] = KEYS;
        whole((math::clamp(pitch, lowest, highest) - lowest).round())
    }

    /// The turns with each sample of the tones of the soundboard, where it [goes along](BoardTuning) by so many semitones.
    pub(super) fn turns(&self, semitones: f64, rate: SampleRate) -> impl Iterator<Item = Point> {
        let ratio = math::semitones_to_ratio(semitones);
        let tones = self.levels.iter();
        tones.map(move |[hertz, _]| turn(ratio * hertz, ratio * board::loss(*hertz), rate))
    }

    pub(super) fn key(&self, place: usize) -> &Key<S> {
        &self.keys[place]
    }
}

/// How all strings are tuned, in semitones, and how long they ring against what is natural.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Tuned {
    pub(super) tuning: f64,
    pub(super) stretch: f64,
    pub(super) decay: f64,
}

impl Tuned {
    pub(super) const USUAL: Self = Self {
        tuning: 0.0,
        stretch: 0.0,
        decay: 1.0,
    };
}

/// How far the soundboard goes along with the tuning.
///
/// Each key is as loud as it is by where its partials are between the tones of the soundboard, so these move with the
/// strings. Whole semitones only take a note to another key, for which the soundboard is right as it is. But a note that
/// rings stays with its key. So how many of them are left out is chosen in silence, and kept while anything sounds.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct BoardTuning {
    left_out: f64,
    /// In semitones.
    pub(super) by: f64,
}

impl BoardTuning {
    /// Further than this it stays where it is, as its highest tones have to fit into the usual sample rates.
    const FURTHEST: f64 = 2.0;

    /// Follows the tuning from where it was, and says whether the soundboard moves.
    pub(super) fn follow(&mut self, before: f64, tuning: f64, is_silent: bool) -> bool {
        if is_silent {
            self.left_out = (tuning + 0.5).floor();
        } else {
            // A jump from key to key is none of the glides that notes go along with.
            self.left_out += (tuning - before).trunc();
        }
        let by = math::clamp(tuning - self.left_out, -Self::FURTHEST, Self::FURTHEST);
        let moves = by.to_bits() != self.by.to_bits();
        self.by = by;
        moves
    }
}

/// The strings that ring along, those with dampers and those without.
#[derive(Debug)]
pub(super) struct Along {
    body: &'static Body,
    /// Their pitches in semitones and their losses.
    strings: Vec<(f64, f64)>,
    damped: usize,
}

impl Along {
    /// The lowest string that has something in common with what is played, as a number of MIDI, and the
    /// highest one.
    const REACH: std::ops::RangeInclusive<u8> = 33..=102;

    pub(super) fn new(body: &'static Body) -> Self {
        let mut strings = Vec::new();
        let mut damped = 0;
        // Each pitch is that of a string, and of overtones of lower ones: here the third partial.
        for key in Self::REACH {
            let place = f64::from(key);
            let octaves = (place - 60.0) / 12.0;
            let loss = numbers::ALONG_LOSS * math::exp2(numbers::ALONG_LOSS_RISES * octaves);
            let lower = octaves - 19.0 / 12.0;
            strings.push((place + stretch(body, octaves), loss));
            strings.push((place - 0.02 + stretch(body, lower), loss * 1.2));
            if place < numbers::UNDAMPED_FROM {
                damped = strings.len();
            }
        }
        Self {
            body,
            strings,
            damped,
        }
    }

    /// The turns with each sample of those with dampers, or of those without.
    pub(super) fn turns(
        &self,
        which: usize,
        tuned: Tuned,
        rate: SampleRate,
    ) -> impl Iterator<Item = Point> {
        let (damped, open) = self.strings.split_at(self.damped);
        [damped, open][which].iter().map(move |(pitch, loss)| {
            let here = pitch + tuned.tuning + wider(*pitch, tuned.stretch);
            let (hertz, highest) = (hertz(here), highest(rate));
            if hertz > highest {
                // Half the sample rate can be just above, and beyond that it would sound at another pitch.
                turn(highest, GONE, rate)
            } else {
                turn(hertz, loss / tuned.decay, rate)
            }
        })
    }

    pub(super) fn banks<S: Sample>(&self, tuned: Tuned, rate: SampleRate) -> [Bank<S, 1>; 2] {
        // The same at each rate, as a sound moves them with each of its samples.
        let gain = math::db_to_gain(numbers::ALONG) / f64::from(rate.hz());
        [0, 1].map(|which| {
            let turns = self.turns(which, tuned, rate);
            let tones = (0..).zip(turns).map(|(name, turn)| Tone {
                turn,
                gains: [
                    gain,
                    0.5 * gain * uneven::by_chance(self.body, name, uneven::ALONG_SIDE),
                ],
            });
            Bank::new(&tones.collect::<Vec<_>>())
        })
    }
}

/// The frequency of a pitch in semitones.
pub(super) fn hertz(pitch: f64) -> f64 {
    440.0 * math::semitones_to_ratio(pitch - 69.0)
}

/// What the hammers are like, each from 0 to 1.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(super) struct Felt {
    pub(super) hardness: f64,
    /// How much brighter hard strikes are than soft ones.
    pub(super) brightens: f64,
    /// How thick the strip of felt is that hangs between them and the strings.
    pub(super) strip: f64,
}

/// How hard a stroke is, for a velocity from 0 to 1, as the logarithm of how stiff the
/// felt is when it hits.
///
/// Felt that is stiffer, and felt that is hit faster, do the same but for the level: a string moves twice
/// as far if it is pushed twice as hard.
fn stroke(octaves: f64, velocity: f64, hammer: Felt) -> f64 {
    let [least, most] = STROKES;
    let struck = |velocity: f64| {
        let slower = numbers::SPEED_BENDS * math::ln(math::max(velocity, 1e-3));
        let soft = (1.0 - velocity) * (1.0 - velocity);
        (felt_bends(octaves) - 1.0) * slower - numbers::MUTED * soft * soft
    };
    let middle = struck(numbers::MIDDLE_STRIKE);
    let up = math::max(octaves, 0.0);
    let strip = numbers::STRIP + numbers::STRIP_RISES * up;
    let hard = middle
        + hammer.brightens * (struck(velocity) - middle)
        + numbers::HARDNESS * (hammer.hardness - 0.5)
        - strip * hammer.strip;
    let lower = numbers::STRIP_SOFT - numbers::STRIP_SOFT_FALLS * up;
    let lower = math::max(lower, 0.0) * math::min(2.0 * hammer.strip, 1.0);
    let soft = numbers::SOFT - lower;
    let below = math::max(soft - hard, 0.0);
    let hard = math::max(hard, soft) - numbers::SOFTER * below / (numbers::SOFTER + below);
    math::clamp(hard, least, most)
}

/// The strings of a key, before a hammer strikes them.
struct Strings<'a> {
    /// The key, counted from the lowest one, and how many octaves it is above the C in the middle.
    key: usize,
    octaves: f64,
    /// Their pitch in hertz, and how stiff they are.
    first: f64,
    stiffness: f64,
    /// Where the hammer hits them, in parts of their length.
    place: f64,
    board: &'a Board,
}

/// A partial of a key.
struct Partial {
    /// The force with which it pulls at the bridge, and by what angle that is ahead of the string.
    force: Point,
    /// Its level at the microphones against that force, for an ear while it judges how loud a note is.
    heard: f64,
    /// Its level beside others as an ear judges it, wherever it is heard.
    judged: f64,
}

impl<S: Sample> Key<S> {
    /// With what an ear judges it by.
    fn new(key: usize, board: &Board, rate: SampleRate) -> (Self, Judged) {
        let octaves = (KEYS[0] + number(key) - 60.0) / 12.0;
        let body = board.body;
        let stretch = stretch(body, octaves);
        let past = math::max(octaves - numbers::PLACE_FALLS_FROM, 0.0);
        let strings = Strings {
            key,
            octaves,
            first: hertz(60.0 + 12.0 * octaves + stretch),
            stiffness: stiffness(body, octaves).into_iter().sum(),
            place: numbers::PLACE - numbers::PLACE_FALLS * past,
            board,
        };
        let highest = highest(rate);
        let mut partials: Vec<_> = (0..PARTIALS)
            .take_while(|partial| strings.hertz(*partial) <= highest)
            .map(|partial| strings.partial(partial))
            .collect();
        let mut all = Vec::new();
        for (index, partial) in partials.iter_mut().enumerate() {
            let parts = strings.parts(index);
            let kept = kept(&parts, strings.first, [0.0, JUDGED]);
            partial.heard *= kept;
            partial.judged *= kept;
            all.extend(parts);
        }
        let rows = strings.strike::<S>(&partials, rate);
        // Those that are computed side by side should be over at about the same time.
        let of_partial = |row: usize, partial: usize| {
            let [across, up]: [f64; 2] = rows[row].partials[partial].map(S::into);
            (Point { across, up }).level()
        };
        let level = |part: &Part| part.share.level() * of_partial(MIDDLE, part.partial);
        let strongest = all.iter().map(level).fold(0.0, math::max);
        let lasts = |part: &Part| math::ln(level(part) / (QUIET * strongest)) / part.loss;
        all.sort_by(|one, other| lasts(other).total_cmp(&lasts(one)));
        let judged = [MIDDLE, SOFT].map(|row| {
            let partials = (0..).zip(&partials);
            let level = |index, partial: &Partial| partial.judged * of_partial(row, index);
            let judged =
                partials.map(|(index, partial)| [strings.hertz(index), level(index, partial)]);
            judged.collect()
        });
        let key = Self {
            body,
            octaves,
            stretch,
            parts: all.into(),
            rows,
        };
        (key, judged)
    }

    /// How a stroke comes out, for a velocity from 0 to 1.
    pub(super) fn stroke(&self, velocity: f64, hammer: Felt) -> Stroke {
        let [least, most] = STROKES;
        let place = (stroke(self.octaves, velocity, hammer) - least) / (most - least);
        let place = place * number(ROWS - 1);
        let row = (0..ROWS - 2).filter(|row| number(row + 1) <= place).count();
        let next = place - number(row);
        let one = 1.0 - next;
        let [this, other] = [&self.rows[row], &self.rows[row + 1]];
        let power = one * one * this.power[0]
            + 2.0 * one * next * this.power[1]
            + next * next * other.power[0];
        let up = math::max(self.octaves, 0.0);
        let falls = self.body.treble_falls * up * up * up + numbers::STRIP_LEVEL * hammer.strip;
        let loud =
            self.body.loud * math::db_to_gain(-falls) * math::powf(velocity, numbers::DYNAMICS);
        // Where the soundboard has no tones, there is nothing to hear.
        let gain = if power > 0.0 {
            loud * (2.0 / power).sqrt()
        } else {
            0.0
        };
        let knock = -numbers::STRIP_KNOCK_FALLS * hammer.strip * up;
        Stroke {
            knock: math::db_to_gain(knock),
            row,
            shares: [gain * one, gain * next],
            soft: math::clamp((number(MIDDLE) - place) / number(MIDDLE - SOFT), 0.0, 1.0),
        }
    }

    /// How many samples a stroke takes before the strings ring by themselves, and until its knock is over.
    pub(super) fn lasts(&self) -> [usize; 2] {
        [self.rows[0].onset.len(), self.rows[0].knock.len()]
    }

    /// Adds samples of the onset of a stroke from the one with this number on, with gains for the strings and the knock.
    pub(super) fn add_onset(
        &self,
        stroke: &Stroke,
        from: usize,
        [strings, knock]: [f64; 2],
        sound: &mut [S],
    ) {
        for (row, share) in self.rows[stroke.row..].iter().zip(stroke.shares) {
            let add = |sound: &mut [S], wave: &[S], gain: f64| {
                let gain = S::from_f64(gain);
                let wave = wave.get(from..).unwrap_or_default();
                for (sample, wave) in sound.iter_mut().zip(wave) {
                    *sample += gain * *wave;
                }
            };
            add(sound, &row.onset, share * strings);
            add(sound, &row.knock, share * stroke.knock * knock);
        }
    }

    /// The level and phase with which one of its parts goes on after the onset.
    pub(super) fn start(&self, stroke: &Stroke, part: &Part) -> Point {
        let [one, next] = [&self.rows[stroke.row], &self.rows[stroke.row + 1]];
        let point = |row: &Row<S>| {
            let [across, up] = row.partials[part.partial].map(S::into);
            Point { across, up }
        };
        let whole = point(one) * stroke.shares[0] + point(next) * stroke.shares[1];
        whole.by(part.share)
    }

    /// How often in a second a damper lets a note fall to 37% that usually damps, and 0 for the keys that
    /// have none.
    pub(super) fn damper(&self) -> f64 {
        if self.octaves * 12.0 + 60.0 > numbers::UNDAMPED_FROM {
            0.0
        } else {
            TIMES / (self.body.release * math::exp2(-numbers::RELEASE_FALLS * self.octaves))
        }
    }
}

impl Strings<'_> {
    /// The name of a partial for what chance decides: one that no other key has, and no tone of the
    /// soundboard.
    fn name(&self, partial: usize) -> u64 {
        const { assert!(PARTIALS <= 100) };
        (1_000 + 100 * self.key + partial) as u64
    }

    /// The pitch of a partial in hertz, counted from 0. It is too high, as the strings are stiff.
    fn hertz(&self, partial: usize) -> f64 {
        let number = number(partial + 1);
        let stiff = |square: f64| 1.0 + self.stiffness * square;
        self.first * number * (stiff(number * number) / stiff(1.0)).sqrt()
    }

    /// How much of a partial the place of the hammer lets through.
    fn struck(&self, partial: usize) -> f64 {
        math::sin(PI * number(partial + 1) * self.place)
    }

    fn partial(&self, partial: usize) -> Partial {
        let hertz = self.hertz(partial);
        let rate = self.board.rate();
        // The strings themselves are heard as well, and swing with the soundboard or against it.
        let sides = self.board.microphones().hear(self.key, hertz, rate);
        let sides = sides.into_iter().zip(self.board.gives(hertz));
        let (mut board, mut heard) = (0.0, 0.0);
        for ([through, close], gives) in sides {
            let gives = gives.by(through);
            board += gives.power() / 2.0;
            heard += (gives.by(Crossing::gives(hertz, rate)) + close).power() / 2.0;
        }
        let dull = hertz / numbers::DULL_FROM;
        let level = math::powf(hertz / self.first, -numbers::TILT)
            / math::powf(1.0 + dull * dull, numbers::DULL / 2.0)
            * math::powf(self.board.yields(hertz).across, numbers::UNEVEN)
            * self.board.colors(hertz);
        let force = level / math::max(board.sqrt(), numbers::LEFT);
        // Where the tones cancel, a note is still heard by how it begins and ends.
        heard += ALWAYS * self.board.gives_even(hertz);
        let ear = crate::strike::heard(hertz);
        // The wave comes from the other end of the string, where each second partial is upside down.
        let way = if partial % 2 == 0 { -1.0 } else { 1.0 };
        Partial {
            judged: ear,
            force: Point::at(way * force, TAU * numbers::TURNED * self.octaves),
            heard: force * heard.sqrt() * ear,
        }
    }

    /// How strongly the bridge pulls at a partial, and how far that moves its pitch.
    fn pull(&self, partial: usize) -> Point {
        let yields = self.board.yields(self.hertz(partial));
        let rises = self.board.body.pull_rises * self.octaves
            + numbers::PULL_PARTIALS * math::log2(number(partial + 1));
        let size =
            self.board.body.pull * math::exp2(rises) * math::powf(yields.across, numbers::UNEVEN);
        // At the lowest sample rates the soundboard has no tones, and the bridge stands still.
        let behind = if yields.across > 0.0 {
            math::clamp(yields.up / yields.across, -1.0, 1.0)
        } else {
            0.0
        };
        Point {
            across: size,
            up: size * numbers::SHIFT * behind,
        }
    }

    /// How many the hammer strikes.
    fn count(&self) -> usize {
        let key = 60.0 + 12.0 * self.octaves;
        let more = numbers::MORE_STRINGS_FROM.iter();
        1 + more.filter(|from| key >= **from).count()
    }

    /// The tones that a partial is made of: those of strings that swing together and drift apart, and
    /// one that swings along the soundboard.
    fn parts(&self, partial: usize) -> Vec<Part> {
        let hertz = self.hertz(partial);
        let of = |what| uneven::by_chance(self.board.body, self.name(partial), what);
        let kilohertz = hertz / 1_000.0;
        let wound = math::exp2(-numbers::WOUND_LOSS_FALLS * (self.octaves + 3.0));
        let loss = numbers::LOSS * math::exp2(numbers::LOSS_KEYS * self.octaves)
            + (numbers::LOSS_RISES + numbers::WOUND_LOSS * wound) * kilohertz * kilohertz;
        let pull = self.pull(partial);
        let part = |share: Point, own: Point| Part {
            partial,
            ratio: (hertz + own.up / TAU) / self.first,
            loss: loss - own.across,
            share,
        };

        let [more, from] = self.board.body.lasting_bass;
        let lasting = numbers::LASTING + more * math::max(-self.octaves - from, 0.0);
        let lasting = math::db_to_gain(lasting + 4.0 * of(uneven::LASTING));
        let apart = numbers::LASTING_APART * (1.0 + 0.5 * of(uneven::LASTING_PITCH));
        let along = part(
            Point::ONE * lasting,
            Point {
                across: -2.0 * numbers::LASTING_PULL * self.board.ends(hertz) * pull.across,
                up: TAU * hertz * apart / CENTS,
            },
        );
        let rest = 1.0 - lasting;
        if self.count() == 1 || pull.across <= 0.0 {
            // One string cannot drift apart from another one, and nor do two at a bridge that stands still.
            return vec![part(Point::ONE * rest, pull * -2.0), along];
        }
        // Two strings that pull at one bridge. The sum of their swings falls with the pull, and turns
        // into their difference and back as they are out of tune with each other.
        let apart = numbers::APART
            * (1.0 + 0.3 * uneven::by_chance(self.board.body, self.name(0), uneven::APART));
        let apart = apart * self.pull(0).across * number(partial + 1);
        let apart = math::min(apart, 0.8 * pull.across);
        let root = (pull.by(pull) - Point::ONE * (apart * apart)).root();
        let [quick, slow] = [pull * -1.0 - root, pull * -1.0 + root];
        let unequal = numbers::UNEQUAL * (1.0 + 0.5 * of(uneven::UNEQUAL));
        let falls = pull * -2.0
            + Point {
                across: 0.0,
                up: apart * unequal,
            };
        let share = (falls - slow).over(quick - slow);
        vec![
            part(share * rest, quick),
            part((Point::ONE - share) * rest, slow),
            along,
        ]
    }

    /// Lets the hammer strike them as hard as each row says.
    ///
    /// The hammer is a mass behind a spring of felt that gets stiffer the more it is pressed. It meets a
    /// string that swings in many ways at once, and is thrown back by the waves that return from its
    /// ends.
    fn strike<S: Sample>(&self, partials: &[Partial], rate: SampleRate) -> Box<[Row<S>]> {
        /// Below so many steps in a second the felt cannot be followed. A hammer that is much lighter
        /// than this one, or felt that is much harder, needs more, or the highest keys never end.
        const FINE: u32 = 176_400;
        /// The seconds after which the push through the frame is over.
        const SETTLED: f64 = 0.004;

        let each = FINE.div_ceil(rate.hz()) as usize;
        let steps = f64::from(rate.hz()) * number(each);

        let strings = number(self.count());
        let mass = numbers::MASS * math::exp2(-numbers::MASS_FALLS * self.octaves) / strings;
        let free = numbers::LENGTH * math::exp2(-numbers::LENGTH_FALLS * self.octaves);
        let length = free / math::powf(1.0 + math::powf(free / numbers::LONGEST, 4.0), 0.25);
        let string = numbers::TENSION / (4.0 * length * self.first * self.first);
        let rises = if self.octaves < 0.0 {
            numbers::FELT_RISES
        } else {
            numbers::FELT_RISES_HIGH
        };
        let bends = felt_bends(self.octaves);
        let felt =
            self.board.body.felt + rises * self.octaves + (bends - 1.0) * math::ln(numbers::SPEED);

        let still = Ways::new(self, partials, string, steps);
        // A lower string has hardly swung once when the hammer leaves.
        let leans = math::clamp(self.octaves - numbers::LEANS_TO, 0.0, 1.0) * still.leans();
        let mut blows: Vec<_> = (0..ROWS)
            .map(|row| {
                let [least, most] = STROKES;
                let hard = least + (most - least) * number(row) / number(ROWS - 1);
                let hammer = Hammer {
                    mass,
                    felt: math::exp(felt + hard) / strings,
                    bends,
                    leans,
                };
                hammer.hit(still.clone(), each, rate)
            })
            .collect();

        // All rows get as long as the longest, so that strokes between them are sums of two.
        let longest = blows.iter().map(|blow| blow.onset.len()).max();
        let longest = longest.unwrap_or_default();
        for blow in &mut blows {
            blow.ways.take_steps_at_once(each);
            while blow.onset.len() < longest {
                blow.onset.push(blow.ways.at_bridge());
                blow.ways.go_on(0.0);
            }
        }
        let falls = self.board.body.knock_falls * math::max(self.octaves, 0.0);
        let gain =
            math::db_to_gain(self.board.body.knock + numbers::KNOCK_RISES * self.octaves - falls);
        let settled = longest + samples(SETTLED, rate);
        let knocks: Vec<_> = blows
            .iter()
            .map(|blow| knock(&blow.pushes, gain, settled, rate))
            .collect();
        // The knock counts as well, or it would be too loud where strings hardly sound: at the top, and
        // most of all when it is struck softly.
        let judged = JUDGED * f64::from(rate.hz()) / 2.0;
        let power = |one: usize, other: usize| {
            let both = knocks[one].iter().zip(&knocks[other]);
            let knocks: f64 = both.map(|(one, other)| one * other).sum();
            blows[one].ways.power(&blows[other].ways, partials) + knocks / judged
        };
        let row = |(row, blow): (usize, &Blow)| Row {
            onset: blow.onset.iter().copied().map(S::from_f64).collect(),
            knock: knocks[row].iter().copied().map(S::from_f64).collect(),
            partials: blow.ways.ends().map(|end| end.map(S::from_f64)).collect(),
            power: [row, (row + 1).min(ROWS - 1)].map(|next| power(row, next)),
        };
        blows.iter().enumerate().map(row).collect()
    }
}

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
                TAU * (part.ratio - parts[0].ratio) * first * seconds,
            );
            part.share.by(turned)
        };
        parts.iter().map(left).fold(Point::ZERO, Point::add).power()
    };
    ((0..LOOKS).map(level).sum::<f64>() / number(LOOKS)).sqrt()
}

/// The samples in some seconds, and a part of one more.
fn samples(seconds: f64, rate: SampleRate) -> usize {
    whole((seconds * f64::from(rate.hz())).ceil())
}

/// What a stroke of the hammer did.
struct Blow {
    /// How the string pulled at the bridge with each sample until the hammer had left, and how the
    /// string pushed the hammer back.
    onset: Vec<f64>,
    pushes: Vec<f64>,
    /// How the string swings after that.
    ways: Ways,
}

/// A hammer that flies at a speed of 1, as the level follows in proportion.
struct Hammer {
    mass: f64,
    /// How hard the felt is, and how much harder it gets the more it is pressed.
    felt: f64,
    bends: f64,
    /// How much of its force is left out of what the string does to the bridge. While it leans on a high string that
    /// swings many times meanwhile, it only moves it aside. Each partial has an angle and a level of its own at the
    /// bridge, and with those this would be a thump that is louder than a soft note under some keys and not under others.
    leans: f64,
}

impl Hammer {
    /// Hits a string at rest, which is computed `each` times for a sample.
    fn hit(&self, mut string: Ways, each: usize, rate: SampleRate) -> Blow {
        /// No hammer stays longer, in seconds, and it has left for good when it has been away this long.
        const LONGEST: f64 = 0.015;
        const AWAY: f64 = 0.000_6;

        let steps = f64::from(rate.hz()) * number(each);
        let (mut place, mut speed) = (0.0, 1.0);
        let (mut away, mut pushes, mut onset) = (0.0, Vec::new(), Vec::new());
        let (mut under_hammer, mut force) = (0.0, 0.0);
        while away < AWAY && pushes.len() < samples(LONGEST, rate) {
            onset.push(string.at_bridge() - self.leans * force);
            let mut push = 0.0;
            for _ in 0..each {
                let pressed = place - under_hammer;
                force = if pressed > 0.0 {
                    away = 0.0;
                    self.felt * math::powf(pressed, self.bends)
                } else {
                    away += 1.0 / steps;
                    0.0
                };
                speed -= force / self.mass / steps;
                place += speed / steps;
                under_hammer = string.go_on(force);
                push += force;
            }
            // The more steps there are in a second, the further they move the string.
            pushes.push(push * f64::from(rate.hz()));
        }
        Blow {
            onset,
            pushes,
            ways: string,
        }
    }
}

/// The push of a hammer as it gets through key and frame, which hold back what is very slow and very
/// fast.
fn knock(pushes: &[f64], gain: f64, samples: usize, rate: SampleRate) -> Vec<f64> {
    let [low, high] = [numbers::KNOCK_FROM, numbers::KNOCK_TO]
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
            gain * last
        })
        .collect()
}

/// The ways in which a string swings under the hammer, one for each partial, and some more that stand still, as
/// they are computed side by side.
#[derive(Debug, Clone)]
struct Ways(Box<[[FourWays; 2]]>);

#[derive(Debug, Clone, Copy)]
struct FourWays {
    places: Points<f64>,
    turns: Points<f64>,
    /// How much the hammer moves each one, how much each one moves the string under it, and how each
    /// one pulls at the bridge.
    struck: Four<f64>,
    gives: Four<f64>,
    force: Points<f64>,
}

impl Ways {
    fn new(strings: &Strings, partials: &[Partial], mass: f64, steps: f64) -> Self {
        /// What moves faster than this in hertz is too fast for the steps, and stands still. It is the
        /// same at each sample rate, as the string would be softer at some of them otherwise.
        const FASTEST: f64 = 38_400.0;

        // Those that are too high to be heard give way under the hammer as well.
        let count = (0..PARTIALS).take_while(|way| strings.hertz(*way) <= FASTEST);
        let still = FourWays {
            places: Points::ZERO,
            turns: Points::ZERO,
            struck: Four::ZERO,
            gives: Four::ZERO,
            force: Points::ZERO,
        };
        let mut ways = Self(vec![[still; 2]; count.clone().count().div_ceil(8)].into());
        for way in count {
            let (hertz, struck) = (strings.hertz(way), strings.struck(way));
            let (four, lane) = (&mut ways.0[way / 8][way / 4 % 2], way % 4);
            four.turns.set(lane, Point::at(1.0, TAU * hertz / steps));
            four.struck.0[lane] = struck;
            four.gives.0[lane] = 2.0 * struck / (mass * TAU * hertz * steps);
            let force = partials
                .get(way)
                .map_or(Point::ZERO, |partial| partial.force);
            four.force.set(lane, force);
        }
        ways
    }

    fn at_bridge(&self) -> f64 {
        let mut sums = [Four::ZERO; 2];
        for ways in &self.0 {
            for (ways, sum) in ways.iter().zip(&mut sums) {
                *sum += ways.places.by(ways.force).up;
            }
        }
        let [one, other] = sums;
        (one + other).sum()
    }

    /// What there is at the bridge if a hammer leans on the string with a force of 1 for long.
    fn leans(&self) -> f64 {
        let ways = self.fours().flat_map(|ways| {
            let struck = ways.struck.0;
            let ways = ways.turns.each().into_iter().zip(ways.force.each());
            ways.zip(struck)
        });
        ways.map(|((turn, force), struck)| (turn * struck).over(Point::ONE - turn).by(force).up)
            .sum()
    }

    /// Goes on by a step in which the hammer pushes, and gives the place of the string under it.
    #[inline]
    fn go_on(&mut self, push: f64) -> f64 {
        let push = Four::all(push);
        let mut sums = [Four::ZERO; 2];
        for ways in &mut self.0 {
            for (ways, sum) in ways.iter_mut().zip(&mut sums) {
                ways.places.across += push * ways.struck;
                ways.places = ways.places.by(ways.turns);
                *sum += ways.places.up * ways.gives;
            }
        }
        let [one, other] = sums;
        (one + other).sum()
    }

    /// From now on, goes on by so many steps at once. That is only right without a push.
    fn take_steps_at_once(&mut self, steps: usize) {
        for ways in self.0.iter_mut().flatten() {
            let one = ways.turns;
            ways.turns = (1..steps).fold(one, |turns, _| turns.by(one));
        }
    }

    /// Where each partial is on its circle.
    fn places(&self) -> impl Iterator<Item = Point> {
        self.fours().flat_map(|ways| ways.places.each())
    }

    /// The force of each partial at the bridge, across and up.
    fn ends(&self) -> impl Iterator<Item = [f64; 2]> {
        let ends = self
            .fours()
            .flat_map(|ways| ways.places.by(ways.force).each());
        ends.map(|end| [end.across, end.up])
    }

    fn fours(&self) -> impl Iterator<Item = &FourWays> {
        self.0.iter().flatten()
    }

    /// The power that is common to this stroke and another one, for an ear.
    fn power(&self, other: &Self, partials: &[Partial]) -> f64 {
        let both = self.places().zip(other.places());
        let common = |((one, other), partial): ((Point, Point), &Partial)| {
            let square = one.across * other.across + one.up * other.up;
            square * partial.heard * partial.heard
        };
        both.zip(partials).map(common).sum()
    }
}

/// It is shared by all pianos of one [`Piano`](super::Piano) and its clones.
pub(super) type Shared<S> = Arc<Instrument<S>>;

#[cfg(test)]
mod tests {
    use super::super::Kind;
    use super::*;

    /// The hammer is computed in steps. If one of its numbers asks for shorter ones, the push grows without
    /// end, and what one hears of that is silence or a crack in the highest keys only.
    #[test]
    fn every_stroke_of_every_key_comes_to_an_end() {
        let kinds = [Kind::Grand, Kind::TallUpright, Kind::SmallUpright];
        let each = kinds
            .into_iter()
            .flat_map(|kind| [8_000, 44_100, 48_000].map(|hz| (hz, kind)));
        for (hz, kind) in each {
            let piano =
                Instrument::<f64>::new(kind.body(), SampleRate::new(hz).expect("a valid rate"));
            for (key, strings) in piano.keys.iter().enumerate() {
                for (index, row) in strings.rows.iter().enumerate() {
                    let waves = row.onset.iter().chain(&row.knock);
                    let all = waves.chain(row.partials.iter().flatten());
                    let highest = all.fold(0.0, |most, one| math::max(most, one.abs()));
                    let is_right = row.power[0] > 0.0 && highest < 1e6 * row.power[0].sqrt();
                    assert!(is_right, "key {key}, row {index} at {hz}: {highest}");
                }
            }
        }
    }
}
