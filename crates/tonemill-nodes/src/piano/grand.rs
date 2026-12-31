//! What the piano is, as numbers. To tune its sound, nothing else has to be read.
//!
//! Each number says what it does to the sound, and which way to turn it. Where a number belongs to a
//! key, it holds for the C in the middle, and another one says how it changes with each octave up. A
//! loss is how often in a second something falls to 37%.
//!
//! What is known of hammers, strings and soundboards gives the shape of all this. The numbers were set
//! against free recordings of grand pianos: the Musical Instrument Samples of the University of Iowa
//! (<https://theremin.music.uiowa.edu/MIS.html>), and the Versilian Community Sample Library
//! (<https://github.com/sgossner/VCSL>), which is in the public domain under CC0. The ear has decided the
//! rest.

// The strings.

/// How far the upper partials are too high because strings are stiff, for the plain strings of the
/// middle and the treble. More sounds harder and more like a bell.
pub(super) const STIFFNESS: f64 = 3.2e-4;
/// By how many octaves the stiffness goes up. Less makes the top purer.
pub(super) const STIFFNESS_RISES: f64 = 1.6;
/// The same for the wound strings of the bass. More makes the lowest notes rougher and their pitch less
/// clear, as on a small piano.
pub(super) const WOUND_STIFFNESS: f64 = 0.76e-5;
/// By how many octaves this goes down. More keeps the roughness to the lowest keys.
pub(super) const WOUND_STIFFNESS_FALLS: f64 = 1.55;
/// How the tuner widens the octaves of the treble. At 1, the second partial of a key meets the first one
/// an octave above it, and at 2, the fourth meets the second, which is wider. Wider octaves shine more,
/// and sound out of tune with instruments that have none.
pub(super) const TREBLE_OCTAVES: f64 = 1.0;
/// The same for the bass. More lets the lowest keys growl further down.
pub(super) const BASS_OCTAVES: f64 = 3.0;
/// No key is further than this from equal temperament, in cents. Less keeps the ends of the keyboard in
/// tune with other instruments.
pub(super) const MOST_STRETCH: f64 = 30.0;
/// The key that is exactly in tune, in octaves above the C in the middle.
pub(super) const TUNED_FROM: f64 = 0.75;
/// The length of the string in meters. Longer is lighter against the hammer, which is darker.
pub(super) const LENGTH: f64 = 0.62;
/// By how many octaves it gets shorter. More makes the treble darker.
pub(super) const LENGTH_FALLS: f64 = 0.9;
/// The length in meters for which the case has room. A larger piano has a clearer bass.
pub(super) const LONGEST: f64 = 2.0;
/// The pull in newtons at which all strings are kept. More makes them heavier against the hammer, which
/// then leaves them sooner: brighter.
pub(super) const TENSION: f64 = 750.0;
/// The keys, as numbers of MIDI, from which on a hammer strikes two strings and three. Two or three can
/// drift apart, so that notes sing longer.
pub(super) const MORE_STRINGS_FROM: [f64; 2] = [30.0, 42.0];

// The hammer. It stays at the string for some thousandths of a second, and what it does there makes the
// color of a note, its edge and its knock.

/// How fast it flies in meters in a second when struck as hard as possible. More is more brilliant.
pub(super) const SPEED: f64 = 4.0;
/// How much slower it is for soft notes, where 1 is in proportion to the velocity. More makes soft notes
/// darker.
pub(super) const SPEED_BENDS: f64 = 1.9;
/// How much softer the outside of its felt is, which is all that a soft stroke meets. More mutes the attack
/// of soft notes, and leaves the others as they are.
pub(super) const MUTED: f64 = 1.5;
/// How soft a stroke is from which on softer ones get darker by less and less, as the natural logarithm of
/// how stiff the felt is, where 0 is the hardest one. Lower makes soft notes darker, and leaves less
/// between the softest ones.
pub(super) const SOFT: f64 = -3.4;
/// How much softer than that the softest one is. More makes the softest notes darker, until the high ones
/// are a thump that a tone follows late. Strokes are only computed down to the least of `STROKES`, in
/// `strings.rs`, so [`SOFT`] less this has to stay above it. Otherwise the softest notes are all alike.
pub(super) const SOFTER: f64 = 1.7;
/// Its mass in kilograms. A heavier one stays longer, which is darker.
pub(super) const MASS: f64 = 0.008_6;
/// By how many octaves this falls. More makes the treble brighter and the bass darker.
pub(super) const MASS_FALLS: f64 = 0.3;
/// How stiff its felt is, as the natural logarithm of the force in newtons at a meter. More is brighter.
pub(super) const FELT: f64 = 21.6;
/// How much that goes up in the bass. Less makes the bass brighter.
pub(super) const FELT_RISES: f64 = 0.85;
/// How much it goes up in the treble. Less turns soft notes there into a mere thump.
pub(super) const FELT_RISES_HIGH: f64 = 2.75;
/// How much stiffer felt gets when it is pressed. More makes a larger difference in color between soft
/// and loud.
pub(super) const FELT_BENDS: f64 = 2.5;
/// How much this goes up. More does the same for the treble.
pub(super) const FELT_BENDS_RISES: f64 = 0.17;
/// How much the control for hardness changes the felt, from one end to the other. More makes it reach
/// further.
pub(super) const HARDNESS: f64 = 5.0;
/// Where it strikes, in parts of the string. Partials with a knot there are missing. Less is thinner.
pub(super) const PLACE: f64 = 0.12;
/// How much closer to the end this is with each octave of the highest keys. More makes the top brighter.
pub(super) const PLACE_FALLS: f64 = 0.022;
/// From where on it gets closer, in octaves above the C in the middle.
pub(super) const PLACE_FALLS_FROM: f64 = 1.33;

// How strong the partials are that the soundboard gives back.

/// By how many times 6 dB each octave of the partials is weaker. More is warmer, less is thinner.
pub(super) const TILT: f64 = -0.54;
/// Above this in hertz they are weaker still. Lower is duller.
pub(super) const DULL_FROM: f64 = 6_000.0;
/// By how many times 6 dB for each octave. More is softer to the ear.
pub(super) const DULL: f64 = 3.4;
/// A partial that moves the soundboard by less than this is weaker by what is missing, where 1 is usual.
/// More lets the board swallow more of them, so the keys are less alike. At 0 it gives all of them back.
pub(super) const LEFT: f64 = 0.93;
/// By which part of a circle the partials of a key are ahead of those an octave below. Near a whole number,
/// such as 0, a lower note takes the first partial away from the one an octave above it, and a pattern of
/// octaves sounds as if through a flanger. Towards the middle between two whole numbers octaves keep the
/// most of it. Other intervals follow as well: what helps octaves and low fifths takes some from twelfths,
/// and single fifths around the middle of the keyboard lose most of one partial that they share.
pub(super) const TURNED: f64 = 0.4;

// How a note rings. The strings of a key pull at the bridge together, and lose their sound fast. As they
// are not tuned quite alike, some of it is left that hardly moves the bridge, and lasts.

/// The loss of the strings by themselves, which is the long end of each note. Less sings longer.
pub(super) const LOSS: f64 = 0.24;
/// By how many octaves this goes up, as short strings lose more at their ends. More dries the treble.
pub(super) const LOSS_KEYS: f64 = 0.76;
/// How much more it is for a partial at a kilohertz, which goes with the square of the pitch. More makes
/// the end of a note darker.
pub(super) const LOSS_RISES: f64 = 0.07;
/// How much of that the wound strings of the lowest C add, as the wire around them rubs. More takes the
/// buzz out of the end of the lowest notes.
pub(super) const WOUND_LOSS: f64 = 0.27;
/// By how many octaves this falls. More leaves it to the lowest keys.
pub(super) const WOUND_LOSS_FALLS: f64 = 2.3;
/// Their loss to the bridge. More makes notes start with a clearer stroke, and shorter.
pub(super) const PULL: f64 = 0.73;
/// By how many octaves this goes up. More dries the treble.
pub(super) const PULL_RISES: f64 = 0.53;
/// By how many octaves it goes up with each octave of the partials. More lets a note get darker sooner.
pub(super) const PULL_PARTIALS: f64 = 0.085;
/// How uneven the soundboard makes this and the levels of the partials, from 0 to 1. At 0 all partials
/// fade alike, as in an electric piano. Too much lets single keys stick out.
pub(super) const UNEVEN: f64 = 0.4;
/// How far the soundboard moves the pitch of what it pulls at. More lets the first and the last part of
/// a partial beat with each other. Too much sounds out of tune.
pub(super) const SHIFT: f64 = 0.5;
/// How far apart the strings of a key are tuned, against what the bridge takes. More lets notes sing
/// longer and beat faster, and at last sounds like a piano in a bar.
pub(super) const APART: f64 = 0.15;
/// How unequally the hammer strikes them, from 0 to 1. More sings louder.
pub(super) const UNEQUAL: f64 = 0.6;
/// How loud the tone is that swings along the soundboard, in decibels against the partial. It hardly
/// moves the bridge, so it lasts. More sings, less is dry.
pub(super) const LASTING: f64 = -17.0;
/// The part of the pull that this one feels. More makes it shorter.
pub(super) const LASTING_PULL: f64 = 0.08;
/// How far it is off in pitch, in cents. This lets the end of a note swell and fall. More does so faster.
pub(super) const LASTING_APART: f64 = 1.6;

// The soundboard, through which all of this is heard. Its own sound is the body of the knock.

/// The pitch in hertz of its lowest tone. Lower sounds like a larger piano.
pub(super) const LOWEST: f64 = 50.0;
/// How far its tones are apart in hertz. Less sounds denser and larger.
pub(super) const SPACING: f64 = 22.0;
/// How much the distance of two of them varies, from 0 to 1. At 0 the knock has a pitch.
pub(super) const SCATTER: f64 = 0.7;
/// No two are closer than this part of their pitch. Less is finer, and costs more.
pub(super) const CLOSEST: f64 = 0.027;
/// Their loss. Less rings longer and sounds hollow, and with much too little one of them beats with a
/// partial next to it: soft notes fade and come back just after the stroke. More is drier.
pub(super) const BOARD_LOSS: f64 = 6.0;
/// How much more it is for each hertz. Less makes the knock ring.
pub(super) const BOARD_LOSS_RISES: f64 = 0.048;
/// Waves below this pitch in hertz take their time to cross it. Lower lets notes begin softer, with the
/// lows after the highs. Higher is more immediate, and at last the highest notes crack.
pub(super) const CROSSES: f64 = 500.0;
/// How loud the push of the hammer is that reaches the board through key and frame, in decibels. More
/// sounds closer and more like wood.
pub(super) const KNOCK: f64 = -65.6;
/// How many decibels more it is. Less brings the thump of the bass forward.
pub(super) const KNOCK_RISES: f64 = -4.0;
/// How many decibels less it is with each octave above the C in the middle, beside that, as the hammers
/// and the ends of the strings get lighter. Less lets one hear the strikes of the high notes apart from
/// their tone, more so the higher they are. More takes the wood out of the top.
pub(super) const KNOCK_FALLS: f64 = 8.0;
/// Below this in hertz the frame holds the push back. Lower thuds.
pub(super) const KNOCK_FROM: f64 = 265.0;
/// Above this in hertz as well. Higher clicks.
pub(super) const KNOCK_TO: f64 = 3_350.0;

// The strings that ring along while the dampers are up.

/// How loud they get within a second, in decibels against what moves them, where the parameter is at 0.
/// More sounds larger and more blurred.
pub(super) const ALONG: f64 = -12.0;
/// Their loss. Less rings longer.
pub(super) const ALONG_LOSS: f64 = 0.6;
/// By how many octaves this goes up. More makes what rings along darker.
pub(super) const ALONG_LOSS_RISES: f64 = 0.4;

/// How much their dampers add to their loss. Less lets them ring on after the pedal.
pub(super) const ALONG_DAMPED: f64 = 14.0;

// How a note ends.

/// The seconds in which the damper takes 60 dB from a note. Longer is softer and less clear.
pub(super) const RELEASE: f64 = 0.6;
/// By how many octaves this falls, as low strings are heavy. More lets the bass run on.
pub(super) const RELEASE_FALLS: f64 = 0.4;
/// Dampers take twice as much from a partial at this pitch in hertz. Lower makes the end of a note
/// darker.
pub(super) const RELEASE_DARKENS: f64 = 4_000.0;
/// How many times as fast the firmest dampers are. More cuts notes off.
pub(super) const RELEASE_FIRMEST: f64 = 5.0;
/// From this key on, as a number of MIDI, there are no dampers. Lower lets more of the treble ring on.
pub(super) const UNDAMPED_FROM: f64 = 89.5;
/// The seconds in which a string that is struck again would lose 60 dB. Less makes repeated notes
/// cleaner.
pub(super) const STRUCK_AGAIN: f64 = 0.3;
/// The seconds for which the hammer does that to it. Longer lets a soft strike silence a loud note.
pub(super) const TOUCH: f64 = 0.03;

// Where it is heard.

/// How far the lowest and the highest key are apart, in decibels between left and right, at half the
/// width. More spreads the keyboard out.
pub(super) const SPAN: f64 = 6.0;
/// How far the partials spread around the place of their key. More is wider, and less clear about where
/// the piano stands.
pub(super) const SPREAD: f64 = 0.75;
/// The span for one who sits in front of the piano, against that of the player. More makes the place of
/// single keys clearer.
pub(super) const FRONT_SPAN: f64 = 0.4;
/// The same for the spread. Less blends more.
pub(super) const FRONT_SPREAD: f64 = 0.75;
/// How much of the strings and hammers themselves is heard close by, beside the soundboard, in decibels.
/// More has more edge.
pub(super) const CLOSE: f64 = -12.0;
/// From where on in hertz. Lower sounds thinner.
pub(super) const CLOSE_FROM: f64 = 2_500.0;
/// From here on in hertz, highs are weaker from far away. Lower is duller.
pub(super) const FAR_FROM: f64 = 1_200.0;
/// By how many decibels. More sounds like the back of a hall.
pub(super) const FAR_DULL: f64 = -14.0;
/// What is left of the width from far away. Less is closer to a point.
pub(super) const FAR_WIDTH: f64 = 0.35;

// How loud it is.

/// The level of a note at full velocity. More leaves less room for chords.
pub(super) const LOUD: f64 = 0.060;
/// How many times 6 dB a note is quieter at half the velocity. More makes the piano livelier, and harder
/// to play evenly.
pub(super) const DYNAMICS: f64 = 1.1;
/// How many decibels the treble is quieter with each octave up. More makes it milder.
pub(super) const TREBLE_FALLS: f64 = 1.8;
/// By how many times 6 dB for each octave the partials move when timbre goes from one end to the other.
/// More makes it reach further.
pub(super) const TIMBRE: f64 = 2.0;

/// Picks one of many pianos of the same make, which differ in everything that is uneven.
pub(super) const SEED: u64 = 6;
