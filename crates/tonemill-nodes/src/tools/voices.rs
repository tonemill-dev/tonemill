//! Which note plays in which voice, without any knowledge of sound.

use std::borrow::Borrow;

use tonemill_core::{Amount, ControlStep, Note, NoteEvent, Pitch, SampleRate, math};

use super::memory::Memory;

/// How many notes play at once.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VoiceMode {
    /// Every note plays, as long as there are voices.
    #[default]
    Poly,
    /// One note plays. A newer one takes over with a new attack. When it ends, the latest of those
    /// that are still held returns, also with a new attack.
    Mono,
    /// As mono, but without a new attack while notes overlap.
    Legato,
}

/// What the time of a [`Glide`] is for.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GlideTime {
    /// For the way from one note to the next, however far it is.
    #[default]
    Step,
    /// For each octave of the way.
    Octave,
}

/// Which notes a [`Glide`] leads to.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GlideNotes {
    /// Those that start while a note is held that has started before. They leave from the latest one
    /// that was held until then.
    #[default]
    Overlapping,
    /// All but the first one.
    All,
}

/// How the pitch slides from one note to the next.
///
/// It leaves from where the pitch of the latest note stands. Notes that start at the same sample all
/// leave from the same one, and never from one another.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Glide {
    /// How long it takes. With 0, or what is not a number, there is no glide.
    pub seconds: f64,
    /// What this time is for.
    pub time: GlideTime,
    /// Which notes it leads to.
    pub notes: GlideNotes,
}

/// Which voice gives way to a new note when all are busy.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GivingWay {
    /// The quietest of those that were released, or else the oldest one that is held, but not the
    /// lowest as long as there is another. This suits what is played with keys that are held.
    #[default]
    ReleasedFirst,
    /// The quietest one, whether it is held or not. This suits sounds that end by themselves, for
    /// which it says nothing that a key is still held.
    Quietest,
}

/// How notes that start are played. It can change at any time, and notes that sound stay as they are.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Playing {
    /// How many play at once.
    pub mode: VoiceMode,
    /// How the pitch slides to them.
    pub glide: Glide,
    /// Which voice makes room for them.
    pub giving_way: GivingWay,
}

/// What an instrument has to do, at once and in the order in which it is told.
///
/// Voices start or go on last, when all events of the sample are heard. So one that has to give way at the
/// very sample at which it would begin is never mentioned, and costs nothing.
///
/// Each one has to be done, or a note hangs, clicks or is missing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VoiceAction {
    /// Compute the voice in this spare place to the end of its fade at once, with everything that
    /// moves it held where it stands, into a [`Tail`](super::Tail) that is added to the sum.
    ///
    /// This happens only in a flood of notes, if all spare places are in use.
    Finish {
        /// The spare place, which is free afterwards.
        place: usize,
        /// What it has played.
        voice: Voice,
    },
    /// Move the state of a voice to a spare place, and let it fade to silence there within
    /// [`Voices::FADE_SECONDS`].
    ///
    /// Nothing else ends it, as its note is over and will not be released: so start its fade, as with
    /// [`Envelope::fade`](super::Envelope::fade), and [free](Voices::free) the place when it is
    /// silent. `slice::swap` moves a state without taking memory.
    Move {
        /// The place of the voice, which is free afterwards.
        from: usize,
        /// The spare place.
        to: usize,
    },
    /// Start a voice in a free place, as its note is once everything of this sample is heard.
    ///
    /// Its state has to begin anew, because the place still holds that of another voice. An
    /// envelope or a filter that goes on from there clicks.
    Start {
        /// The place.
        place: usize,
        /// What it plays.
        voice: Voice,
    },
    /// Let the voice in this place go on with another note, without a new attack. The note is as it is once
    /// everything of this sample is heard, and can be the one that the voice has played before.
    Continue {
        /// The place of the voice.
        place: usize,
        /// What it plays from here on.
        voice: Voice,
    },
    /// Release the voice in this place.
    Release {
        /// The place of the voice.
        place: usize,
        /// How fast.
        velocity: Amount,
    },
}

/// Decides which note plays in which place, for an instrument that keeps the sound of each place.
///
/// The first places are for voices, as many as may play at once, and the others are spare. When all
/// voices are busy, one [gives way](GivingWay) to a new note. It fades in a spare place, while the new
/// note starts at its own sample.
///
/// An instrument computes the sound up to an event, does what the event leads to, and goes on. How it
/// cuts the sound otherwise makes no difference.
///
/// ```
/// # use std::f64::consts::TAU;
/// # use tonemill_core::{ControlStep, Line, NoteAction, NoteEvent, NoteId, Pitch, Amount, SampleRate, math};
/// # use tonemill_nodes::tools::{
/// #     Envelope, EnvelopeRates, EnvelopeTimes, Memory, Playing, Tail, VoiceAction, Voices,
/// # };
/// /// What is kept for each place: here a sine and its envelope.
/// #[derive(Default)]
/// struct Sound {
///     cycles: f64,
///     envelope: Envelope,
/// }
///
/// impl Sound {
///     /// Adds a stretch at one pitch. Better ones follow the pitch from sample to sample.
///     fn add_to(&mut self, hertz: f64, rates: &EnvelopeRates, sound: &mut [f64]) {
///         let mut levels = vec![0.0; sound.len()];
/// #       let sustain = Line::new(0.5, 0.5, ControlStep::new(32).expect("a power of two"));
///         self.envelope.process(rates, sustain, 0, &mut levels);
///         for (sample, level) in sound.iter_mut().zip(levels) {
///             *sample += level * math::sin(TAU * self.cycles);
///             self.cycles += hertz / 48_000.0;
///         }
///     }
/// }
///
/// let rate = SampleRate::new(48_000).expect("a valid rate");
/// let mut voices = Voices::new(16, rate, ControlStep::for_rate(rate));
/// let mut sounds: Vec<Sound> = (0..voices.places()).map(|_| Sound::default()).collect();
/// let mut tail = Tail::new(rate);
/// let rates = EnvelopeTimes { attack: 0.0, decay: 0.1, release: 0.3 }.rates(rate);
///
/// # let action = NoteAction::Start {
/// #     id: NoteId(1),
/// #     pitch: Pitch::new(69.0).expect("in range"),
/// #     velocity: Amount::ONE,
/// # };
/// # let (sample, events) = (100, [NoteEvent::new(100, action)]);
/// // The sound up to `sample` has been computed, and these events happen there.
/// let level = |sounds: &Vec<Sound>, place: usize| sounds[place].envelope.level();
/// let playing = Playing::default();
/// voices.hear(sample, &events, playing, &mut sounds, level, |sounds, action| match action {
///     VoiceAction::Start { place, voice } => {
///         // Nothing of what the place has kept may go on.
///         sounds[place] = Sound::default();
///         sounds[place].envelope.start();
///     }
///     // The pitch comes from `voices`, and nothing else changes here.
///     VoiceAction::Continue { .. } => {}
///     VoiceAction::Release { place, .. } => sounds[place].envelope.release(),
///     VoiceAction::Move { from, to } => {
///         sounds.swap(from, to);
///         sounds[to].envelope.fade();
///     }
///     VoiceAction::Finish { place, voice } => {
///         let hertz = voice.pitch(sample).hertz();
///         let mut later = 0;
///         while !sounds[place].envelope.is_over() {
///             let mut fade = [0.0; 32];
///             sounds[place].add_to(hertz, &rates, &mut fade);
///             tail.add(later, &fade);
///             later += fade.len();
///         }
///     }
/// });
///
/// // The sound from there on.
/// let mut sound = [0.0; 32];
/// for place in 0..voices.places() {
///     let Some(voice) = voices.voice(place) else {
///         continue;
///     };
///     sounds[place].add_to(voice.pitch(sample).hertz(), &rates, &mut sound);
///     // And at the end of a control step:
///     sounds[place].envelope.end_step();
///     if sounds[place].envelope.is_over() {
///         voices.free(place);
///     }
/// }
/// tail.add_to(&mut sound);
/// # assert!(sound[1] > 0.05 && voices.voice(0).is_some());
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Voices {
    rate: SampleRate,
    step: ControlStep,
    /// How many places are not spare.
    first_spare: usize,
    places: Box<[Option<Voice>]>,
    /// Notes that are held and do not sound, in any order.
    waiting: Box<[Option<Held>]>,
    /// The note that began to sound last.
    latest: Option<Voice>,
    /// Notes that have started so far.
    started: u64,
}

/// A note, and which one it is, counted from the first.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Held {
    note: Note,
    order: u64,
    /// The sample at which it started.
    start: u64,
    first_pitch: Pitch,
}

/// What a place holds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Voice {
    held: Held,
    is_held: bool,
    /// The sample at which it began to sound.
    start: u64,
    slide: Option<Slide>,
    untold: Option<Untold>,
}

/// What the instrument still has to be told of a voice, once all events of the sample are heard.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Untold {
    /// Whether it goes on with its note, and does not start.
    goes_on: bool,
    /// How fast it is released, if the note has ended at the same sample.
    release: Option<Amount>,
}

impl Untold {
    fn action(self, place: usize, voice: Voice) -> VoiceAction {
        // If the note has ended, the release follows.
        let voice = Voice {
            is_held: true,
            ..voice
        };
        if self.goes_on {
            VoiceAction::Continue { place, voice }
        } else {
            VoiceAction::Start { place, voice }
        }
    }
}

/// The way from an earlier pitch, in semitones, to that of a note.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Slide {
    from: f64,
    start: u64,
    /// Its length in samples, above 0.
    samples: f64,
}

impl Voice {
    /// The note that it plays, or has played until it was released.
    #[must_use]
    pub const fn note(&self) -> &Note {
        &self.held.note
    }

    /// The pitch with which the note started, as the key says, before any bend. It tells which sound a
    /// kit plays.
    #[must_use]
    pub const fn first_pitch(&self) -> Pitch {
        self.held.first_pitch
    }

    /// Whether the note is still held. A voice that fades in a spare place has none any more.
    #[must_use]
    pub const fn is_held(&self) -> bool {
        self.is_held
    }

    /// The pitch at a sample, with the glide to the note and with its bends.
    #[must_use]
    pub fn pitch(&self, sample: u64) -> Pitch {
        let pitch = self.held.note.pitch(sample);
        let Some(slide) = self.slide else {
            return pitch;
        };
        let passed = sample.saturating_sub(slide.start);
        // More samples than fit are longer than any glide.
        let passed = u32::try_from(passed).map_or(f64::INFINITY, f64::from);
        if passed >= slide.samples {
            return pitch;
        }
        let way = (slide.from - pitch.semitones()) * (1.0 - passed / slide.samples);
        // Between two pitches, there is always one.
        Pitch::new(pitch.semitones() + way).unwrap_or(pitch)
    }
}

impl Voices {
    /// How long a voice fades after it has given way.
    pub const FADE_SECONDS: f64 = 0.005;

    /// Notes that are held without sounding, for mono and legato: as many as MIDI has pitches. If
    /// there are more, the oldest is forgotten and does not return.
    const WAITING: usize = 128;

    /// So many voices, at least one, and as many spare places, at least four.
    #[must_use]
    pub fn new(voices: usize, rate: SampleRate, step: ControlStep) -> Self {
        let voices = voices.max(1);
        let places = voices + voices.max(4);
        Self {
            rate,
            step,
            first_spare: voices,
            places: vec![None; places].into(),
            waiting: vec![None; Self::WAITING].into(),
            latest: None,
            started: 0,
        }
    }

    /// All places, the voices first and then the spare ones.
    #[must_use]
    pub const fn places(&self) -> usize {
        self.places.len()
    }

    /// The voice in a place, if there is one.
    ///
    /// # Panics
    ///
    /// If there is no such place.
    #[must_use]
    pub const fn voice(&self, place: usize) -> Option<&Voice> {
        self.places[place].as_ref()
    }

    /// The voices that sound, with their places, among them those that fade in spare ones.
    pub fn sounding(&self) -> impl Iterator<Item = (usize, &Voice)> {
        let places = self.places.iter().enumerate();
        places.filter_map(|(place, voice)| voice.as_ref().map(|voice| (place, voice)))
    }

    /// Tells that the voice in a place has become silent, so that the place is free again. A voice
    /// can do so while its note is still held, as a bell does.
    ///
    /// # Panics
    ///
    /// If there is no such place.
    pub fn free(&mut self, place: usize) {
        let voice = self.places[place].take();
        if let Some(voice) = voice.filter(Voice::is_held) {
            self.wait(voice.held);
        }
    }

    /// Ends a control step of all voices, and tells whether none sounds any more. `end_step` does so
    /// for the sound in a place, and tells whether nothing is left of it, so that the place is
    /// [free](Self::free) again.
    pub fn end_step_with(&mut self, mut end_step: impl FnMut(usize) -> bool) -> bool {
        for place in 0..self.places() {
            if self.places[place].is_some() && end_step(place) {
                self.free(place);
            }
        }
        self.sounding().next().is_none()
    }

    /// Finds out what the events of one sample lead to, and lets `act` do it with an instrument, or
    /// whatever part of it keeps the sound of each place.
    ///
    /// They have to come together, in their order, as [`Stretch::pieces`](tonemill_core::node::Stretch::pieces)
    /// gives them. If all notes of a chord end at once, none of them returns.
    ///
    /// The events can be a slice of them, or an iterator that leaves some out or changes them.
    ///
    /// `sample` is that of the sound which comes next. That is the sample of the events, unless they
    /// have come too late.
    ///
    /// `level` is asked how loud the voice in a place is by then, on any scale that is the same for
    /// all of them, when one has to give way. What is not a number is the quietest. A voice that has
    /// not started yet counts as the loudest.
    pub fn hear<T: ?Sized>(
        &mut self,
        sample: u64,
        events: impl IntoIterator<Item: Borrow<NoteEvent>>,
        playing: Playing,
        instrument: &mut T,
        level: impl Fn(&T, usize) -> f64,
        act: impl FnMut(&mut T, VoiceAction),
    ) {
        self.hear_with(
            sample,
            events,
            playing,
            &mut Given {
                instrument,
                level,
                act,
            },
        );
    }

    fn hear_with(
        &mut self,
        sample: u64,
        events: impl IntoIterator<Item: Borrow<NoteEvent>>,
        playing: Playing,
        instrument: &mut impl Sounds,
    ) {
        let is_poly = playing.mode == VoiceMode::Poly;
        let leaves_from = self.pitch_to_leave(sample, playing.glide.notes);
        // A voice whose note has ended, while it is open whether another note takes it over.
        let mut ended = None;
        for event in events {
            let event = event.borrow();
            self.tell(event, |place, voice, velocity| {
                if is_poly || ended.is_some() {
                    voice.release(place, velocity, instrument);
                } else {
                    ended = Some((place, velocity));
                }
            });
            let Some(note) = Note::start(event) else {
                continue;
            };
            self.started += 1;
            let held = Held {
                note,
                order: self.started,
                start: sample,
                first_pitch: note.pitch(sample),
            };
            let voice = self.begin(sample, held, playing.glide, leaves_from);
            if is_poly {
                self.play(voice, playing.giving_way, instrument);
            } else {
                let overlaps = self.is_any_held() || self.waiting.iter().any(Option::is_some);
                let goes_on = overlaps && playing.mode == VoiceMode::Legato;
                let ended = ended.take().map(|(place, _)| place);
                self.play_alone(voice, goes_on, ended, instrument);
            }
        }

        if let Some((place, velocity)) = ended {
            let returns = if self.is_any_held() {
                None
            } else {
                self.take_waiting()
            };
            if let Some(held) = returns {
                let voice = self.begin(sample, held, playing.glide, leaves_from);
                let goes_on = playing.mode == VoiceMode::Legato;
                self.play_alone(voice, goes_on, Some(place), instrument);
            } else if let Some(voice) = &mut self.places[place] {
                voice.release(place, velocity, instrument);
            }
        }
        for (place, voice) in self.places.iter_mut().enumerate() {
            let Some(voice) = voice else { continue };
            let Some(untold) = voice.untold.take() else {
                continue;
            };
            instrument.act(untold.action(place, *voice));
            if let Some(velocity) = untold.release {
                instrument.act(VoiceAction::Release { place, velocity });
            }
        }
    }

    /// Tells every note of an event, and `end` of the voices whose notes end with it.
    fn tell(&mut self, event: &NoteEvent, mut end: impl FnMut(usize, &mut Voice, Amount)) {
        let (rate, step) = (self.rate, self.step);
        for waiting in &mut self.waiting {
            waiting.take_if(|held| held.note.hear(event, rate, step).is_some());
        }
        if let Some(latest) = &mut self.latest {
            latest.tell(event, rate, step);
        }
        for (place, voice) in self.places.iter_mut().enumerate() {
            let Some(voice) = voice else { continue };
            if let Some(velocity) = voice.tell(event, rate, step) {
                end(place, voice, velocity);
            }
        }
    }

    /// A voice that begins at this sample, with its glide from a pitch in semitones.
    fn begin(&mut self, sample: u64, held: Held, glide: Glide, leaves_from: Option<f64>) -> Voice {
        let glides = glide.notes == GlideNotes::All
            || (self.places.iter().flatten())
                .filter(|voice| voice.is_held)
                .map(|voice| &voice.held)
                .chain(self.waiting.iter().flatten())
                .chain([&held])
                .any(|held| held.start < sample);
        let slide = leaves_from.filter(|_| glides).and_then(|from| {
            let octaves = match glide.time {
                GlideTime::Step => 1.0,
                GlideTime::Octave => (from - held.note.pitch(sample).semitones()).abs() / 12.0,
            };
            let samples = glide.seconds * octaves * f64::from(self.rate.hz());
            (samples > 0.0).then_some(Slide {
                from,
                start: sample,
                samples,
            })
        });
        let voice = Voice {
            held,
            is_held: true,
            start: sample,
            slide,
            untold: Some(Untold {
                goes_on: false,
                release: None,
            }),
        };
        self.latest = Some(voice);
        voice
    }

    /// The pitch in semitones from which notes glide at this sample.
    fn pitch_to_leave(&self, sample: u64, notes: GlideNotes) -> Option<f64> {
        let latest = match notes {
            GlideNotes::All => self.latest,
            GlideNotes::Overlapping => {
                let held = self.latest_held().and_then(|place| self.places[place]);
                held.or_else(|| {
                    let waiting = self.waiting.iter().flatten();
                    let latest = waiting.max_by_key(|held| held.order)?;
                    // It has no voice, and so no glide either.
                    Some(Voice {
                        held: *latest,
                        is_held: true,
                        start: latest.start,
                        slide: None,
                        untold: None,
                    })
                })
            }
        };
        latest.map(|voice| voice.pitch(sample).semitones())
    }

    /// Plays a note beside all others.
    fn play(&mut self, voice: Voice, giving_way: GivingWay, instrument: &mut impl Sounds) {
        let free = self.voices().position(Option::is_none);
        let place = free.unwrap_or_else(|| {
            let place = self.first_to_go(voice.start, giving_way, instrument);
            self.give_way(place, instrument);
            place
        });
        self.places[place] = Some(voice);
    }

    /// Plays a note instead of all others, which wait if they are held. If it goes on, it takes over
    /// the voice of the latest one that is held, or else the one whose note has just `ended`.
    fn play_alone(
        &mut self,
        voice: Voice,
        goes_on: bool,
        ended: Option<usize>,
        instrument: &mut impl Sounds,
    ) {
        let place = self.latest_held().or(ended).filter(|_| goes_on);
        // A voice that has not started yet starts with the newer note instead.
        let is_sounding =
            |place: &usize| self.places[*place].is_some_and(|voice| voice.has_started());
        let goes_on = place.filter(is_sounding);
        for place in 0..self.first_spare {
            let Some(other) = self.places[place] else {
                continue;
            };
            if other.is_held {
                self.wait(other.held);
            }
            if goes_on == Some(place) {
                self.places[place] = Some(Voice {
                    start: other.start,
                    untold: Some(Untold {
                        goes_on: true,
                        release: None,
                    }),
                    ..voice
                });
            } else {
                self.give_way(place, instrument);
            }
        }
        if goes_on.is_none() {
            self.places[0] = Some(voice);
        }
    }

    /// Frees the place of a voice.
    fn give_way(&mut self, place: usize, instrument: &mut impl Sounds) {
        let voice = self.places[place].take();
        let Some(mut voice) = voice.filter(Voice::has_started) else {
            return;
        };
        if let Some(untold) = voice.untold.take() {
            instrument.act(untold.action(place, voice));
        }
        let spare = self.first_spare..self.places.len();
        let free = spare.clone().find(|place| self.places[*place].is_none());
        let to = free
            .or_else(|| self.quietest(spare, instrument))
            .unwrap_or(self.first_spare);
        if let Some(voice) = self.places[to] {
            instrument.act(VoiceAction::Finish { place: to, voice });
        }
        self.places[to] = Some(Voice {
            is_held: false,
            ..voice
        });
        instrument.act(VoiceAction::Move { from: place, to });
    }

    /// The voice that gives way if all are busy.
    fn first_to_go(&self, sample: u64, giving_way: GivingWay, instrument: &impl Sounds) -> usize {
        let is_protected = |place| giving_way == GivingWay::ReleasedFirst && self.is_held(place);
        let others = (0..self.first_spare).filter(|place| !is_protected(*place));
        if let Some(quietest) = self.quietest(others, instrument) {
            return quietest;
        }
        let held = || {
            let voices = self.voices().enumerate();
            voices.filter_map(|(place, voice)| voice.map(|voice| (place, voice.held)))
        };
        // Of equally low ones, the newest stays.
        let lowest = held().min_by(|(_, one), (_, other)| {
            let pitch = |held: &Held| held.note.pitch(sample).semitones();
            let by_pitch = pitch(one).total_cmp(&pitch(other));
            by_pitch.then(other.order.cmp(&one.order))
        });
        let lowest = lowest.map_or(0, |(place, _)| place);
        let others = held().filter(|(place, _)| *place != lowest);
        let oldest = others.min_by_key(|(_, held)| held.order);
        oldest.map_or(lowest, |(place, _)| place)
    }

    /// The quietest voice in some places. Of equally quiet ones it is the oldest.
    fn quietest(
        &self,
        places: impl Iterator<Item = usize>,
        instrument: &impl Sounds,
    ) -> Option<usize> {
        let voices = places.filter_map(|place| {
            let voice = self.places[place]?;
            let level = if voice.has_started() {
                math::max(instrument.level(place), 0.0)
            } else {
                f64::INFINITY
            };
            Some((level, voice.held.order, place))
        });
        let quietest = voices.min_by(|(level, order, _), (other_level, other_order, _)| {
            level.total_cmp(other_level).then(order.cmp(other_order))
        });
        quietest.map(|(_, _, place)| place)
    }

    /// The places that are not spare.
    fn voices(&self) -> impl Iterator<Item = &Option<Voice>> {
        self.places[..self.first_spare].iter()
    }

    fn is_held(&self, place: usize) -> bool {
        self.places[place].is_some_and(|voice| voice.is_held)
    }

    fn is_any_held(&self) -> bool {
        self.latest_held().is_some()
    }

    /// The voice whose note is held and started last.
    fn latest_held(&self) -> Option<usize> {
        let held = (0..self.first_spare).filter(|place| self.is_held(*place));
        held.max_by_key(|place| self.places[*place].map(|voice| voice.held.order))
    }

    /// Remembers a note that is held and does not sound.
    fn wait(&mut self, held: Held) {
        // A free one first, and then that of the oldest.
        let place = (self.waiting.iter_mut()).min_by_key(|place| place.map(|held| held.order));
        let place = place.filter(|place| place.is_none_or(|oldest| oldest.order < held.order));
        if let Some(place) = place {
            *place = Some(held);
        }
    }

    /// The latest of the notes that wait, which then waits no longer.
    fn take_waiting(&mut self) -> Option<Held> {
        let latest = (self.waiting.iter_mut()).max_by_key(|place| place.map(|held| held.order))?;
        latest.take()
    }
}

impl Voice {
    /// Lets the note hear an event. If it ends with it, the answer is how fast it is released.
    fn tell(&mut self, event: &NoteEvent, rate: SampleRate, step: ControlStep) -> Option<Amount> {
        let ended = self.is_held.then(|| self.held.note.hear(event, rate, step));
        let ended = ended.flatten();
        self.is_held &= ended.is_none();
        ended
    }

    /// Whether the instrument knows of it, though maybe not yet with which note it goes on.
    fn has_started(&self) -> bool {
        self.untold.is_none_or(|untold| untold.goes_on)
    }

    /// Lets the instrument release it, once it knows with which note.
    fn release(&mut self, place: usize, velocity: Amount, instrument: &mut impl Sounds) {
        if let Some(untold) = &mut self.untold {
            untold.release = Some(velocity);
        } else {
            instrument.act(VoiceAction::Release { place, velocity });
        }
    }
}

/// An instrument as [`Voices`] sees it.
trait Sounds {
    /// How loud the voice in a place is.
    fn level(&self, place: usize) -> f64;

    fn act(&mut self, action: VoiceAction);
}

/// What was given to [`Voices::hear`].
struct Given<'a, T: ?Sized, L, A> {
    instrument: &'a mut T,
    level: L,
    act: A,
}

impl<T: ?Sized, L: Fn(&T, usize) -> f64, A: FnMut(&mut T, VoiceAction)> Sounds
    for Given<'_, T, L, A>
{
    fn level(&self, place: usize) -> f64 {
        (self.level)(self.instrument, place)
    }

    fn act(&mut self, action: VoiceAction) {
        (self.act)(self.instrument, action);
    }
}

impl Memory for Voices {
    fn reset(&mut self) {
        self.places.fill(None);
        self.waiting.fill(None);
        self.latest = None;
        self.started = 0;
    }

    /// Silent once no place is in use.
    fn end_step(&mut self) -> bool {
        self.places.iter().all(Option::is_none)
    }
}
