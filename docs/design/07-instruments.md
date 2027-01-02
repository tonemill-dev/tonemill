# Instruments

- **Status:** Approved
- **Date:** 2026-12-27
- **Overview:** [overview.md](overview.md)

## Problem

An instrument turns notes into sound. Most of the work is the same in all of them: starting notes at the exact sample, holding many at once, giving up one when there are too many, following a finger that bends or presses. Four instruments that differ as much as possible show whether the core serves them all.

**Goals.** Voices solved once, for these instruments and for those of others. Tones that are clean up to the top of the range at every rate. Four instruments that make music.

**Done when**

- With the profile *render*, a saw at any pitch from 20 Hz to 10 kHz has no false tone above -120 dB, and all its harmonics up to 0.9 of Nyquist within 0.1 dB.
- A note starts at the exact sample at every block size, or at the next one where a piano has half the rate, and its attack is the same every time.
- Taking a voice never clicks.
- Each note can bend, press and change its timbre on its own.
- The owner has listened to each of them, and to eight sounds made with them.

## Approach

![Parts](diagrams/07-instruments-parts.svg)
(source: diagrams/07-instruments-parts.mmd)

**Voices.** A shared tool knows which note plays in which place, and nothing of sound. It answers each event with what to do, such as start in this place, or move that one to a spare place. The instrument keeps the state of its voices, computes many of them side by side, and tells the tool how loud they are.

**Tones from tables.** A periodic wave is read from tables that hold a fixed number of harmonics, one table for each octave. The voices of the synthesizer compute at twice the rate, so harmonics that come and go do so above Nyquist, where the oversampler removes them. The sum of all voices comes down once. The control side computes the tables, and all instruments share them.

**Four instruments.**

| Instrument | Method | Proves |
|---|---|---|
| Synthesizer | Two oscillators and noise, a filter with drive, envelopes, slow oscillators | Tables, voices, glide, the oversampler, audio-rate inputs |
| Struck | Decaying partials, set at the strike: bells, mallets, plucks | Long tails, rest, hundreds of tones at once |
| Piano | Hammer, strings and one soundboard, computed from what is known of them | Many long notes at once, a pedal, an instrument that is the same in every session |
| Drum kit | A sound for each pitch: tuned decay, noise, click | Exact attacks, chance, noise at every rate |

**Tuned noise** is a fifth one, for breaths of air at the pitch of a note and for strings in the wind. None of the four can make it: the synthesizer has a single filter for each voice, and its noise trembles once that is narrow.

**Additive** is a sixth one, for pads, organs and basses that lie under everything for minutes. In the synthesizer, two notes of a chord whose harmonics nearly meet flutter, and no filter can take that away. A sound that is made of partials can: the ones that would flutter give way.

A sound such as "warm pad" is a set of parameter values for one of them, or a group with effects behind it.

**Sound without notes.** Wind, surf, running water and the air of a room have no notes. The nodes `noise`, `surf` and `stream` sound as long as they are in a graph, and their level is a parameter that a curve, a hand or an envelope moves.

**Presets.** Each instrument lists such sounds as places to start from, each with an id, a name, a category and one sentence on how it sounds and when to use it. For the drum kit, each is a kit on the keys of General MIDI, and one that leaves some of them silent says so. An application copies the values into a node, so a saved graph does not depend on them. Ids are as permanent as the names of parameters, and all the rest may change with any version. All presets of this repository are behind the feature `presets` of `tonemill-nodes`, which is on by default, and without it none of them is compiled in.

## Structure

In `crates/tonemill-nodes/src`:

| File | Responsibility |
|---|---|
| `tools/voices.rs` | Notes to voices: polyphony, mono, legato, glide, giving way |
| `tools/tables.rs` | Tables for waves, and reading them |
| `tools/envelope.rs` | Envelopes |
| `tools/noise.rs` | White noise, pink noise, which has the same strength in each octave, and brown noise, which is darker still. All sound equally loud at every rate |
| `tools/moving_noise.rs` | Noise for left and right whose colour moves and whose loudness stays |
| `tools/waves.rs` | When waves come to a shore, and how high they are |
| `tools/partials.rs` | Many decaying sines at once |
| `tools/carriers.rs` | Sines that carry something slow, such as noise: two gains for each side move the level and the phase |
| `tools/slow_noise.rs` | The noise that a sine carries, which makes a band around its pitch |
| `tools/meetings.rs` | Which tones of a chord give way, as they would tremble with a stronger one |
| `tools/burst.rs` | Short noise, as of a stick or of wires |
| `tools/tail.rs` | The ends of voices that lost their place |
| `tools/settling.rs` | Where a partial lies that agrees with the keyboard |
| `sustained.rs` | The sound of a note that lasts, made of such sines, and which of its tones give way |
| `synthesizer.rs`, `struck.rs`, `piano.rs`, `drums.rs`, `tuned_noise.rs`, `additive.rs` | One instrument each, with a folder for its parts |
| `noise.rs` | The node for noise |
| `surf.rs` | The node for the surf, with a folder for its waves and its filters |
| `struck/materials.rs`, `piano/numbers.rs`, `drums/kit.rs` | What the materials, the piano and the drums are, as numbers. To tune a sound, nothing else has to be read |
| `synthesizer/breath.rs` | The noise that air adds to a tone |
| `presets.rs` in the folder of each instrument that has presets | Its presets. Most effects have such a file as well |
| `piano/strings.rs`, `piano/board.rs`, `piano/microphones.rs`, `piano/even.rs`, `piano/sound.rs` | The keys with their strings and hammers, the soundboard, the microphones, how loud each key is there, and the sound of one note |
| `strike.rs` | What the struck instrument, the piano, the drum kit, tuned noise and the additive instrument share |

## Boundaries and contracts

### Voices

**Modes.** *Poly* plays every note. *Mono* plays one: a new note takes over with a new attack. *Legato* is mono without a new attack while notes overlap. In the last two, the note before returns when the newer one ends and it is still held. All events of one sample are heard together, so a chord can end at once in any order, and a voice starts, or goes on in legato, only after all of them.

**Giving way.** The number of voices is a setting. When all are busy, the note that gives way is, in this order: the quietest of those that were released, then the oldest that is held, but never the lowest one that is held as long as another can go. It fades within 5 ms on a spare voice while the new one starts at its exact sample. An instrument can choose that loudness alone decides, as drums need it.

**Glide** has a time, either for each step or for each octave, and applies to notes that overlap, or to all. Notes that start at the same sample do not glide from each other.

**Envelopes.** A note that is held stays alive when its sustain reaches zero, and comes back with it. Decay and release take at least 1 ms. An attack can take no time, which drums want, and suits tones that start at phase zero.

**Changes of a note** reach the voice of that note in the control step in which they apply. Pitch always bends. Pressure and timbre act on these, each with a depth as a parameter:

| Instrument | Pressure | Timbre |
|---|---|---|
| Synthesizer | Raises level and cutoff | Moves cutoff and the width of the pulse |
| Struck | Damps the note | Changes its brightness |
| Piano | Damps the note, with a depth that begins at 0, as a key does nothing more once it is down | Changes its brightness |
| Drum kit | Chokes the sound | Moves its tone |
| Tuned noise | Raises the level | Moves the high cut |
| Additive | Raises the level | Moves the high cut |

**Chords** in the note signal are there for nodes that follow the harmony. Of these instruments two can hear them: the struck one if its partials are tuned to the chord, and the additive one if it is set to give way to what others play.

**Restarting.** The phase of a tone at the start of a note is either fixed, so that each attack is the same, or by chance, so that chords spread. Chance follows from the seed, the node, the id of the note, where it came from and the time at which it starts, so a key can be the id of its notes.

**Settings** are only what fixes memory or is a list: the number of voices, own waves, own partials, the map of the drums. All else is a parameter. Where a change cannot be heard cleanly in a note that sounds, such as another wave or material, it holds for the notes that start afterwards.

### Tones

- No harmonic below 0.9 of Nyquist changes its level while the pitch bends or glides.
- A table depends on the wave and on its number of harmonics. A higher rate adds tables for low notes. Tables are not part of a snapshot.
- Those of the built-in waves are ready when a node is made. The node type holds them. All cores that are given copies of the same type share them, and they stay for as long as one of these copies or a node that uses them does. So an instrument that comes and goes with the music computes them once.
- Waves are saw, pulse with a width that can move, triangle, sine, and any single cycle that an application gives as harmonics.
- The synthesizer has no latency. Its way down from the higher rate uses filters with minimum phase, which delay sound by a small part of a millisecond, the highest pitches most. In return, a wave with sharp edges peaks further above full scale than it would with a constant delay.

### Synthesizer

Two oscillators with waves, detune, level and up to nine voices in unison each; a ring of one by the other and frequency modulation of one by the other; a position between two waves for each oscillator, which a slow oscillator can move; noise in white, pink or brown, which can differ between left and right; breath around the tone; a filter with low, band and high pass at 12 or 24 dB, resonance up to its own tone, and drive; one envelope for level, and one for the filter, the pitch, the depth of frequency modulation and the level of each oscillator; two slow oscillators that can follow the tempo and come in late. A mono audio input modulates the frequency of all voices. The output of all instruments is stereo.

While the frequency is modulated at audio rate, by this input or by the other oscillator, the voices compute at eight times the rate. The highs lose a little. The false tones of a saw at 48 kHz, for modulators up to 4.8 kHz, stay below:

| Pitch up to | Depth of once its frequency | Twice |
|---|---|---|
| 2.5 kHz | -110 dB | -97 dB |
| 5 kHz | -98 dB | -88 dB |
| 10 kHz | -90 dB | -80 dB |

The table holds for modulation by a sine with a wide margin. A saw or a pulse as the modulator comes closest to it.

In *draft* it is twice the rate, where deep modulation has false tones that can be heard.

With drive, the curve and all behind it compute at 32 times the rate in *render*, or 16 times from 88.2 kHz up, and at a lower one in *draft*. The tables of a voice then end at about 43.5 kHz at every rate of the session, so a driven sound is the same at all of them. In *render* that leaves nothing in the upper half of what a quarter of this rate allows, also behind a ring. So the oscillators, the noise and the filter compute at a quarter of it, and what leaves the filter is raised from there. The filters that raise it have a wide gap to work in. They need few sections, and delay all that is heard by the same few millionths of a second. The rate of *draft* leaves no such room, and a voice computes everything at it.

Frequency modulation makes tones up to any height. With it, a driven voice computes everything at the rate of the curve. Single notes up to 15 kHz keep false tones below -100 dB, also when driven 16 times. Driven notes above 5 kHz with frequency modulation or a ring keep them below -85 dB. A driven voice costs several times as much as one without drive, and most when it sounds alone, as voices are computed side by side. It is never mixed with the same voice without drive, as they do not line up.

The width of a pulse can change by 0.1 during each cycle of the tone at twice the rate. Beyond that the highs get duller, so the synthesizer computes at eight times the rate when the width moves faster.

Drive, modulation and rings can give a voice a constant offset, which adds up in a chord and thumps at the start and the end of a note. So such voices pass a high-pass at 5 Hz before the envelope of the level. The lowest tones lose next to nothing there.

Without unison, both oscillators of a note begin nearly in step, at most a sixth of a cycle apart by chance. So the lowest harmonic of two that are slightly detuned starts each note at about the same level, where it could otherwise be missing in one note and full in the next, and repeated notes still do not sound alike. A fixed phase is the same in every synthesizer and for every seed.

If the second oscillator modulates the first or rings with it, a start at any point would leave a constant part, and the note would thump. So both enter a movement that leaves little of it: the second one is at its peak while the first one is at 0. A fixed phase starts there, and chance enters the same movement anywhere, so repeated notes still differ. An uneven pulse as the first wave cannot be cured this way, and a saw as the second one leaves some of the thump. Where the second one is heard as well, the attack takes at least 1 ms.

When the envelope or a knob moves the depth of modulation during a note, each change of it would leave a constant part too, by where the second oscillator is at that moment. So with each change the first one is also moved by what the second one has added up to until then. This has to follow each sample: held for a control step, it would make false tones. A depth that jumps within one control step can be heard as a small tick in a dark sound, like a jump of a level. A note that begins without modulation keeps its constant part when a knob brings some in, as its oscillators have not entered that movement.

**Between two waves** an oscillator plays a mixture of their harmonics, and stays as strong as with one of them. Only harmonics that are opposite in both waves take away from each other. The slow wave *wander* goes to another level with each cycle, without a step.

**Breath** is one noise that multiplies the slope of a voice, behind the filter and before the drive. So every harmonic has noise close around it, which follows pitch, level and colour, also in a tone that only the filter makes. The noise reaches half the pitch to each side, at most 100 Hz, and falls twice as fast beyond the pitch. It is bent so that it never exceeds the slope, or the edges of a saw would leap far above the note. Its level is the one on a sine, and waves with strong high harmonics get more. A note begins with more of it, most of which is gone after 0.1 seconds.

A note sounds the same wherever in a control step it begins. The level follows its envelope at each sample. What the filter envelope moves goes in lines from one end of the control step to the other, and where a fast attack, decay or release bends too much for that, the voices with such an envelope go through the step in shorter parts. The other voices do not notice. So the sound of an envelope does not depend on the length of the control step either.

A slow oscillator that follows the tempo returns to the bars within about two cycles after its rate has changed or the music has jumped, and never runs backwards. One that starts again with each note does not follow the bars.

A slow oscillator can take some seconds to its full depth in each note, as vibrato does when somebody plays. All that it moves grows together. The time is fixed when a note starts, and a legato note goes on with the movement of the one before.

Unison spreads voices between left and right so that the sum in mono keeps its level within 1.5 dB.

### Struck

A set of partials with their ratio, level and decay, from a choice of materials or given by the application. Hardness of the strike, place of the strike, damping when released, stretch of the tuning, and noise of the strike. Velocity changes brightness as well as level.

Each partial that an application gives has a ratio to the pitch, a level, and the seconds in which it falls by 60 dB. A second list can say how slowly each of them builds up, as the energy of a gong goes from its lows to its highs after the stroke. The swell goes from none of that to all of it. All partials get louder by what a note loses to the build-up, so it stays about as loud over its whole length, and its first moment is softer. The stretch makes octaves wider or narrower than pure.

The partials of an application can also be given one by one, 16 of them, each with a pitch, a level and a decay as parameters. They all begin at silence, and sound with the material *own*, together with those of the list if there is one. A note reads them at its strike and keeps them. So while they move, one instrument turns slowly into another from note to note, and nothing that rings glides. The list is the way for a bell with many partials, and the parameters are the way for one that changes.

**Tuned to the chord.** The overtones of a bell are no harmonics, so its minor third rubs in a major chord. If the tuning of the partials is set to the chord, those between the note and five times its pitch that are no whole multiples move to the nearest note of the chord in the note signal. They keep a minor third away from each other, or fall on one pitch. For a partial that will still ring when the next chord begins, only notes that both chords have count. Where none fits, it goes to an octave of the note itself. The strike settles this as well. It works for every material.

**The high cut** is a gain for each partial, as a filter with 12 dB per octave would have it, and it also moves what rings. It counts from the pitch of the note up, so that high notes stay as loud as low ones. A low cut makes most notes darker and only a little softer. What it takes away is not made up for, so when it opens again, a note is as loud as if there had been no cut.

**Sway, attack and decay.** Beside each of the first four partials there can be a weak second tone, some tenths of a hertz away, so that a note sways like a real bell, as fast in low notes as in high ones. The bells among the materials have such pairs already. The second tones can also come in over some seconds, and lean to the two sides, so that a note opens and sways from left to right while it stays as loud in the middle, as a singing bowl does. The attack lets the tone come slowly, as from a glass that is rubbed. High notes can fade sooner than what the material or the application says.

At their defaults, none of these changes anything.

The partials of a note lie by turns to the left and to the right, and the half that sounds more lies closer to the middle. The keys spread only a little, around the middle of those that are usual for the material, and further where nearly all of a note is one partial, as in a marimba. So a part leans to neither side, and where it lies is up to the mixer.

The materials follow recordings in the public domain, which the file of numbers names. The church bell and the small bell follow what founders tune and how such bells ring. The two halves of each partial are unequal, so a partial sways and never vanishes, and each partial sways at a rate of its own. A strike on a bell is one short push, and how long it lasts decides what it starts. Metal lets go at once, so the many high partials of a bell begin in step: they add up to a click and ring on. Felt stays longer and leaves them out, so the start is dull. The hardness goes from one to the other. The bells and the tubes are made this way. The bars and the strings have a short noise for the mallet or the pick. In the low notes of the church bell, the minor third and the prime below it step back, as the ear cannot part them there and hears them rub against each other. Tubular bells above C5 are smaller copies of the one there, as tubes of the same thickness would sound more and more like a minor third towards the top.

### Piano

A grand, a tall upright and a small upright are kinds of one node, chosen by a setting. All of them are computed in the same way from different numbers: how stiff the thick strings are, how soft the hammers, how much the soundboard takes from the strings and what it gives of low and high tones, how loud the knock is, and how fast the dampers. A grand has a deep bass that rings for long. A tall upright has less of the lowest tones. A small one has softer hammers, and a rough bass with more of their knock. The dampers of both are slower.

A hammer of felt meets the strings of a key, is pressed and is thrown back. How long that takes decides which partials sound, so soft notes are dark without a filter. This is computed once for each key at some strengths, and a strike lies between two of them. Below a certain strength, strikes get darker by less and less. With softer felt still, the high keys would be a thump without a tone. What the hammer pushes also goes through key and frame into the soundboard: that is the knock. It gets weaker towards the top, as hammers and strings get lighter, so one hears it as a part of each note and not beside it.

Each partial is a pair of tones that lose their sound to the bridge, fast and slowly, and a weak one that lasts. All notes go through one soundboard, a bank of tones that all start in the same direction, as otherwise soft notes would fade and come back. It makes keys and partials uneven, always in the same way: a piano belongs to no seed. On a real piano each string meets it at a place of its own. Here the partials of a key are turned by an angle that grows with the key. Without that, notes with partials in common would take them from each other, most of all octaves.

With the sustain pedal, a second bank stands for the other strings. They belong to the same piano, so the tuning, the decay and the dampers hold for them as well. The highest keys have no dampers. How loud these strings ring along is a parameter in decibels, where 0 is usual. It acts behind them, so what rings already follows it at once.

Switches and notation programs change the pedal in a few hundredths of a second, in which dampers hardly begin. So a pedal that jumps from fully down to fully up is a change, whatever follows. What only the pedal held fades until it is silent, with all that rings along. So do notes whose keys go up before the pedal is down again, while dampers would still be at work. This belongs to each note: one whose key is held until then is caught, and rings on. Everything else is followed as it is, half a pedal too, and any way through the places between, as pianists lift the pedal a little or briefly to thin a sound. A parameter turns it off.

Many uprights can let a strip of felt down between hammers and strings. Here a parameter does it for every kind, from none to twice as thick as usual. It makes the hammers softer and the notes quieter, and the knock goes along. Hard strikes are brighter than soft ones, and a second parameter says how much, from none to about twice what recorded grands have. Half of its way is usual. It leaves the level alone, and a strike of middle strength keeps its color.

Nobody strikes the notes of a chord at quite the same time. So each hammer arrives a little late, by chance and by no more than a parameter says, from nothing to 20 ms. The usual value is half a millisecond, which nobody hears as time: it lets the partials that notes share meet in another way at each strike. Only the hammer waits. The key, its dampers and the pedal follow the notes at once, so nothing is held or lost because of it, and there is no latency. Each render of a piece has the same chance.

A second parameter lets the strength of each note be off by chance, by up to 30 percent of what was played. Usually it is nothing. A soft note is off by as small a part as a loud one, so none gets lost, and none gets stronger than the strongest strike.

The hardness of the felt, the noise of the hammer, the strip of felt and what velocity does act at the strike. Timbre begins when the hammer has left the strings, and gets to where it is to be within some milliseconds.

A pair of microphones hears the piano. It has a place, over the hammers or over the strings, at the player, in the curve of the case, behind the piano or in front of it, and can be moved from there, further away and further apart. The same places mean something else on an upright, whose strings hang down: over the hammers is over its open top, over the strings is where the lower panel is off, and behind is at the back of the soundboard. The panels of an upright can also be off, with the lid up, and then it is brighter for microphones in front of it, by as much as one chooses. So where they are belongs to the kind of piano, as does where its bridges are. Usually both microphones stand in one point and face apart, so a key differs between the sides in level alone, and mono loses next to nothing. For a wider piano they can stand apart, and how much they hear from the sides and from behind is a parameter as well. Everything else follows from distances. Each key comes from where its strings pull at the bridge, and is heard first at the microphone that is closer to it. Highs come from there as well. Each tone of the soundboard swings with a pattern of its own in the air, so its level differs from place to place, the more so the higher it is. The strings and hammers themselves are heard close by, and beside the soundboard the lows are weaker, as sound from one side of it meets that from the other. Each side hears all keys about equally loud in every place, but for a smooth lean to where their hammers are: a high key has only one or two partials, and a soft note few, so where a place hardly hears them, the key is made louder. The soundboard goes along with the tuning, so this holds for a piano that is tuned higher or lower as well. As a whole the piano leans to no side. With the usual pair, no region of pitches loses much more in mono than two sounds would that have nothing to do with each other.

Microphones can be moved while the piano plays. A real one would bend the pitch on its way. Here levels go to those of the other place within some tenths of a second, and delays so slowly that they change the pitch by no more than 3 cents.

A setting gives a second pair, with a place and an output of its own, for a close and a distant sound that can be mixed. The two are lined up, so that both hear a note at the same time. Otherwise the mix would lack the same pitches in every note, as if through a filter with holes. Real pairs have this fault, and engineers move their recordings to cure it. A parameter turns that off, and then the pair that is further away hears everything as much later as it does in the air, which has more depth. Even when both are lined up, single high keys can be softer in the mix, as each pair hears the soundboard in its own way. Without the setting there is nothing of it, neither work nor memory.

What is computed of the keys follows from the kind of piano, the rate at which it is computed and the type of the samples alone. The node type holds it, as that of the synthesizer holds its tables. The first piano of a kind at a computing rate takes much longer to make than any other node, so long that the sound can stop where one thread makes nodes and computes sound, as in a browser. There an application prepares an edit with a piano before the music begins, and drops it.

A piano has nothing to give above 9.5 kHz, so it can be computed at half the rate of the session, for much less work, and a filter raises its sound to the whole rate. The setting *computing rate* follows the quality unless somebody fixes it at half or whole: *render* takes the whole rate, and *draft* takes half, as does any profile with reduced fidelity. Half of 96 kHz is 48 kHz, and half of 44.1 kHz just holds all partials. Half of 32 kHz would not, so there the piano keeps the whole rate, as it does where a rate or a control step cannot be halved. At half the rate the highs are a trace louder, and notes begin at every other sample. The filter has minimum phase, as that of the synthesizer has: at the usual rates the sound comes about a tenth of a millisecond later, and the highest partials two to four times as late. The piano gives 0 as its latency, as this is no single number of samples, and too little to be heard. All parameters act in front of the filter, so a curve still meets the notes that it is drawn for. A higher rate than that of the session would change next to nothing, so there is none.

### Drum kit

The sounds and the pitches that play them are settings, with a standard kit in the order of General MIDI. Brushes on a snare are beyond that, and a kit can have them in any place. Each sound has tuning, decay, tone, noise, level and place, and one level moves the whole kit. Sounds in the same choke group end each other, as an open and a closed hi-hat do. Repeated notes differ slightly by chance, and how much is a parameter.

The sweep of a brush follows the speed of the hand that draws it: the faster, the louder and the brighter. It goes one way, or there and back with a slow and dark turn between. The decay says how long that takes, so a hand can be slowed down or hurried on its way. The same parameter as for repeated notes says how unevenly that hand presses, and it does so while the sweep sounds.

A sound rings until it has decayed, so the end of a note means nothing. The choke group is a parameter that begins with what is usual for the sound. Sounds that start at the same sample do not end each other.

A cymbal is one plate, so each place of the kit that is one has a single set of partials and noises, and every strike adds to them. A roll costs as much as one strike that rings. What differs from strike to strike goes into what is added: the velocity, chance, and how much the highs build up. What moves the plate as a whole follows the note of its last strike: bend, pressure and timbre. The plate glides to the bend and the timbre of that note, so a soft strike does not make what rings leap.

A cymbal that rings answers to the next strike. The stick damps a little of what rings, the highs more than the lows and a hard strike more than a soft one. The energy that is left goes on with that of the strike to the high partials, so what a strike adds is brighter than on a silent cymbal. A roll of hard strokes swells up to a limit. One of soft strokes gets darker as a whole, as its lows ring longest.

In detail:

- A voice has the noise of the stick for itself. That of the last strike lives as long as the plate rings, so that its note can still choke it.
- A voice that gives way takes only the stick with it. The plate rings on as the note left it.
- When loudness decides who gives way, that of the plate counts for its last strike.
- A sound of the same choke group stops the whole plate. The next strike on it lets it ring again. A plate is not stopped by its own strikes.

The kick, the snare and the toms follow recordings of one jazz kit in the public domain. A cymbal needs many partials within each band that the ear hears as one, at irregular distances. With a few, each band beats in a pattern that never changes, which sounds like modulation. Noise adds what lies closer still, and after a hard strike the highs build up.

### Noise

Noise in stereo with a slope from white, at 0 dB for each octave, over pink to brown, at -6 dB. A low and a high cut by 6 dB with each octave, a width, a movement, gusts, and a level. It has no input and no settings, and each value is a parameter that can move at any time.

**Loudness.** Only the level is a volume. Whatever the slope, the cuts, the width and the movement are, the noise is as loud as at the start by the weighting of ITU-R BS.1770, within 1 dB. What lies above 20 kHz does not count. So a cut can open during a piece and nobody has to correct the level.

**Slope.** Eight bends down lie at fixed places, one and a half octaves apart, and behind each of them the noise bends back up, sooner or later as the slope says. All of them are computed side by side as one sum, of which only the shares move. So a slope that moves neither ticks nor rings. Up to 0.3 of the sample rate it keeps the slope within 1.5 dB. Above that, dark noise strays further, where next to nothing of it is left.

**Movement.** Each of the eight parts gets darker and brighter on its own, along a sine with a pace of its own that begins somewhere by chance. At the full depth, the slope of a part goes 3 dB up and down, as far as white and brown allow.

**Width.** Above 200 Hz, left and right have as much in common as the width says. Below, they have the more, the lower the noise is, so its lows keep their strength in mono.

**Gusts.** One strength, which chance moves, stands for the speed of the wind. It makes the noise louder and opens the high cut, so level and colour go together. It is the sum of four swells, each 2.6 times as fast as the one before and weaker, as real wind has no pace of its own. The highs follow half a second later. The mean loudness stays within 2 dB at any depth, or within 2.5 dB if the gusts are quick and all of them sudden. So the strongest gusts are far above it, and deep ones need a lower level. Some gusts can come within about a second, by a parameter of their own that says how many: a swell of its own for each, which counts where it is stronger than the wind at that moment, and fades slowly.

Wind is all around, so by default a gust comes everywhere at once, while the noise itself is as wide as its width says. A parameter lets the gusts differ between left and right: the two fast swells blow on each side for themselves, and a gust reaches one side a little before the other.

**Waves.** The same strength can come as waves instead: one after the other, a fifth of the time rising and then falling, in sets of about seven, with heights and distances that differ. Some break much brighter than others that are as loud. In between, gusts and waves mix. A surf close by, with its boom, roar and wash at places of their own, is the node `surf`.

It has no input that could wake it, so it never rests. While its level is silence it computes no sound, and what was heard before has no part in what follows.

### Surf

A beach on which waves break one after the other. Like `noise` it has no input and no settings, never rests, and computes no sound while its level is silence.

**Waves.** A wave does not break everywhere at once, but in seven pieces, spread over the time that a parameter gives. Each piece has a boom, a roar and a spray, which begin one after the other and fade at paces of their own. After them the water runs up the beach and drains. When the waves come and how high they are follows from the same chance as in `noise`: in uneven sets of about seven. A wave keeps what the parameters say when it begins, as a note does, so that none is torn when a value leaps. Only the time between waves, the level, the width and the surf in the distance follow at once.

**Distance.** Each piece has a distance. The further away it is, the softer and duller it is, and the less of it comes straight from its place. While a wave breaks it comes closer or goes away, as chance says, and a parameter says how far. Between left and right nothing moves, unless another parameter asks for it.

**One row of filters.** Many independent noises with the same spectrum add up to one noise whose power is the sum of theirs. So all pieces of all waves, the wash and the surf in the distance share two noises, one for what both sides have in common and one for what sets them apart, and one row of filters for each. Only the gain of each of the seven bands moves. So a wave costs little more than its gains, and nothing can leap or ring. At rates below 32 kHz the wash gets softer and duller, as there is no room for its highest band.

**Even noise.** Within a piece, the noise is as even as it is by itself. Unrest between 10 and 40 Hz and short clicks were tried, as they are in recorded surf. They sounded like an overdriven microphone.

### Stream

Running water, from a brook over stones to calm water. Like `surf` it has no input and no settings, never rests, and computes no sound while its level is silence. It is for water in which single bubbles are heard. A waterfall is noise, and `noise` makes it.

**Bubbles.** Water sounds by the air that it takes in. Each bubble rings for a moment, the lower the larger it is. There are three kinds. Gulps of air come at up to 15 places, each with a size and a loudness of its own. Tiny bubbles come everywhere, all the time. A few small and bright ones can stand out now and then, which is the sparkle.

**Gulps.** What is heard of a gulp is one large bubble, whose pitch may bend upwards as it comes to the surface. Much softer ones break off it, tiny ones come just before it, and a few more around it are its splash. Now and then another large one follows, softer and after a pause, and then perhaps one or two more after longer pauses. A quick run of equally loud bubbles was tried, and sounds artificial.

**Trickle.** Tiny bubbles come by themselves all the time and fill the pauses between the gulps. The parameter *trickle* is their level, and without them these pauses are silent. When places get busy, they swell far less than the gulps do, as that would sound like gusts.

There is no noise in the water. A real stream has some between its bubbles, but here even noise sounds like wind, and a crowd of short bursts of it as if something rubbed against a microphone.

**Chance and time.** What comes, and when, follows only from the seed, the node, the time on the clock and the parameters. With more flow the same gulps still come, and others between them. A jump to a moment sounds like playing up to it, as long as the parameters have not moved in the seconds before. What already rang there is missing, and would mostly have faded within a tenth of a second. For what follows a gulp, the node looks back over the last five seconds, with the parameters as they are at that moment. In very slow water, a few bubbles that would come later than that are left out, with a jump and without one.

**What the parameters say.** Flow is how much water there is. It adds gulps, and some places. Calm takes most of the tiny bubbles away. It also leaves fewer places, and these get busy and calm by more, so there are pauses. Speed is how fast it all goes. In slow water, gulps are rarer and softer, what follows them takes longer, and the places take longer to get busy and calm again, while the tiny bubbles of the trickle only get a little softer. Below a speed of 0.2 a gulp stays as it is there, as it would fall apart if it took still longer. Only the pauses grow, as uneven as before, and the trickle gets softer. With the usual flow there are about 130 gulps in a minute at a speed of 0.2, and 7 at the slowest, 0.01. With little flow, the slowest water is nearly empty, with pauses that can last for minutes. The control is logarithmic, so that the slow end has room.

A bubble keeps what the parameters say when its gulp is taken, so none is torn when a value leaps. One of the trickle keeps what they say when it comes. Only the level follows at once. A sparkle is no gulp. The node finds its few bubbles again in every control step, by the speed of that moment. So if the speed moves while they come, one of them can come twice or not at all.

**Loudness.** Only the level is a volume. With any flow, size and calm, and any speed from 0.2 on, the mean loudness is at most about 1.5 dB above the usual one and 4 dB below it. It is lowest in calm water with little flow, where a few bubbles cannot make up for the rest. Without the trickle, such water is softer still. In slower water nothing makes up for the gulps that are missing, or else what lies between them would come up instead. So the slowest water is about 7 to 13 dB softer than the usual one, by what flows, with the trickle as it begins. The node works out how loud each kind of sound will be and sets one gain for all. The more a sound consists of a few single bubbles, the further these stand out of the mean. So no bubble can get louder than a fixed level, which leaves room for the others that ring beside it. There is no limiter.

**Voices.** At most 32 bubbles ring at once, and that number is fixed. Each is one tone that begins on both sides at once. On its own side it is louder, and its wave is a little ahead. Where room gets scarce, the softest ones fade within a few control steps, so nothing clicks. That keeps places free for those to come. Only if more begin at once than there are free places is one left out. A bubble that would ring above 16 kHz at any time is left out at every rate, and at low rates also one above half the sample rate, as it would fold back.

### Tuned noise

Each note has four bands of noise. Each lies so many semitones above or below the note, by default at the note and its octaves. A band is air, from 50 to 500 Hz wide, or rings, which makes it a tone that swells and fades by chance. One parameter fades between both, at the same power. No band has a width in between, because noise in a band of some hertz trembles.

The [resonators](06-effects.md) make something close to it from the sound that they hear, and are the ones to take if that is a drum, a voice or a mix. Tuned noise makes its own noise. It costs a fraction of plain noise through the resonators, keeps its loudness, and can be as wide as a breath.

**Bands as sines.** Noise around a pitch is a sine whose level and phase move slowly at random. So what is random needs about a thousand values in a second, with lines between them, and for each sample only sines are computed. A bend turns the sines faster, and nothing rings in a filter that moves.

**Loudness.** Only the level is a volume, as in the node `noise`. A note is as loud with one band as with four, dark or bright, as air or ringing. A chord is about as loud as its loudest note, as in the resonators.

**Hiss.** Wind and breath are heard above every pitch too. A soft hiss for all notes together can lie over the bands. It comes and goes with the loudest note, and the bands make room for it, so nothing gets louder. By default there is none.

**Movement.** Each band of each note swells and fades by itself. Gusts do the same with each of the four bands in all notes together. Both have one pace.

**Notes that beat.** Where ringing bands of two notes are so close that they would tremble with each other, the weaker one fades within about two seconds, and comes back once it is alone. A note that comes slowly counts for as much as is heard of it, and one that has ended for little. Air trembles anyway, so there nothing gives way.

### Additive

A note is a sum of 16 partials. Each has a pitch, a level and a decay as parameters, so all of them can move while notes sound. They begin as the harmonics of a saw.

The struck instrument has partials as well. It is the one to take for what is hit or plucked and rings by itself: it sets hundreds of tones at the strike and leaves them alone. The additive one holds few of them and moves each. The synthesizer is the one for sharp, loud and quick sounds, as it has all harmonics, drive and fast modulation.

**Agreement.** A partial within a fifth of a semitone of the keyboard moves onto it. So the fifth harmonic of a note is the major third that another note plays, and both are one tone. Where partials of two notes would still tremble with each other, the weaker one gives way, as in tuned noise. The first partial never does, so no note gets lost. It can also give way to the chord in the note signal, which something else plays. Both can be turned off, for a single line with a steady wave.

**Sway.** Beside each partial there is a weaker one, by default 0.3 Hz away. Both together lean from one side to the other and never vanish on either. In unison there are two of them, one on each side, and the sound spreads and closes again.

**Loudness.** Only the level is a volume. A note is about as loud with one partial as with 16, with any cut, breath or width. What moves within a note is heard as such: a sweep, a decay, a swell. Neither its lowest partial nor its strongest one is louder in a sweep than after it, so it does not go under while it opens.

**Touch.** What starts a note is heard as a short noise: a finger that leaves a string, a bow, or the breath in a pipe. It has a level against the note and a time in which it fades, and lies below the high cut as that is when the note starts. By default there is none.

**Cut.** The high cut and its resonance are gains, one for each partial, as a filter with 12 dB per octave would have them. They hold for the pitches that the partials have at each moment, and nothing rings when they leap.

## Critical procedures

**Taking a voice** (protects exact attacks without clicks).

1. The voice that gives way is moved to a spare place, with its state.
2. There it fades to silence within 5 ms. Its note is over and hears nothing more.
3. The new note starts in the free place at its own sample, not after the fade.
4. A voice that is taken at the sample at which it started has made no sound, and needs no place.
5. There are as many spare places as voices, and at least four. If all are busy, the quietest fading voice is computed to its end at once, with its parameters and modulation held where they stand, into a short tail that is added to the sum. So also a flood of notes does not click.

**Choosing a table** (protects against false tones). The table follows the pitch without jumps, and two neighbours fade into each other in the upper half of the gap between them. Under modulation at audio rate it holds for the highest pitch of the last 0.2 s and then sinks slowly, whatever the length of a control step. If it followed every swing of the pitch, the change of tables would itself be a false tone that can be heard in high notes, also at eight times the rate.

## Decisions

| Decision | Alternatives rejected | Reason |
|---|---|---|
| Voices at twice the rate, one table for each octave | 6 to 24 tables for each octave at the rate of the session; steps repaired by short curves | Even 24 tables miss the level of harmonics near 0.9 of Nyquist by several decibels, and any such set takes a multiple of the memory. A voice costs twice as much, which is still little. Repair with few points left false tones that anyone hears |
| A driven voice computes at a quarter of the rate of the curve up to its filter, and at the whole one if its frequency is modulated | Everything at the rate of the curve; raising from twice the rate of the session, with or without a steep filter before it | Everything at one rate gives the same sound for much more work. From twice the rate, a steep filter before the curve shifted the highest harmonics, and some tones of a driven saw came out far too loud. Without it, the sound depended on the rate of the session. A quarter of the rate leaves room for a gentle filter. Under modulation, the levels of the harmonics would move |
| Eight times the rate while modulated, and a held pitch | Twice; a table for every step or every sample | Deep modulation stays clean, where twice the rate leaves false tones that can be heard |
| Pressure and timbre with usual targets | None, or fixed ones | An expressive keyboard works at once, and a depth of zero turns it off |
| Voices as a tool | Voices in the core | Nodes of others may have none, or their own |
| Four instruments | One for each kind of sound | A kind of sound is a set of values. More types prove nothing more about the core |
| A piano of its own | A material of the struck instrument; recordings | What makes a piano is what its parts do to each other: hammer and string, strings and bridge, all notes and one soundboard. A list of partials for each note has none of this. Recordings need files and memory |
| A node for noise without notes | Noise as an instrument with voices; the noise of the synthesizer | Wind has no beginning that a note could give. Held notes would each add a noise of their own, and a player would have to hold one all the time. The synthesizer has three colours and no movement in them, and computes much that such a noise does not need |
| A node of its own for the surf | More parameters for `noise`; a group of several `noise` nodes | One noise has one colour at a time, and no boom, roar and spray side by side. In a group, each part would need the same waves at the same time, and each piece a node of its own |
| A node of its own for running water | More parameters for `noise`; the struck instrument, played by chance | Noise has no single bubbles. An instrument needs notes, and an application would have to send hundreds in a second, which would then depend on what came before |
| Tuned noise as an instrument | More noise in the synthesizer; only a recipe of `noise` and resonators | Four bands with swells of their own are more than one filter can give. The recipe rings, but gives no breath, its loudness follows the chord, and a scene of several costs too much |
| Own partials as parameters too | Only the list of the setting; a parameter that fades between two lists; a type of its own | Another list makes another node, and its notes have to fade out while the next ones ring in. Two lists fix where the way leads. A type of its own would repeat all that strikes, damps and spreads a note |
| Additive as an instrument of its own | The synthesizer with own waves; struck sounds that are held | A wave is one tone, so none of its harmonics can give way or sway alone. The struck instrument computes its tones once, at the strike, which is why it can have hundreds. Holding and moving them costs more for each, and all of that would be for nothing in a bell |
| Partials for struck sounds | Physical models with loops | Every partial can be placed and never folds back. Models with loops can be built as graphs |

Smaller choices: [decisions file](07-instruments.decisions.md).

## Test plan

**Unit tests**

| File | Behaviours | Coverage |
|---|---|---|
| `tools/voices.rs` | Each mode with known melodies; random notes: never more voices than allowed, no note left hanging; the order of giving way | 95% |
| `tools/tables.rs` | Every harmonic against its formula, at pitches and rates chosen at random | 95% |
| `tools/envelope.rs` | Shapes, ends, a release in every part | 95% |
| `tools/noise.rs` | Strength in each octave at every rate; the same chance gives the same noise | 95% |
| `tools/partials.rs` | Pitch and decay over a minute, in both sample types | 95% |
| `noise.rs` | The slope and the cuts at every rate, the same loudness whatever moves, no tick and no burst when a parameter leaps | 90% |
| `surf.rs` | When waves come, how long each breaks, that it comes closer or goes away, the same at every rate, no crackle, no tick when a parameter leaps | 90% |
| `stream.rs` | The same loudness whatever flows, what each parameter does, a trickle that fills the pauses, long and uneven pauses in the slowest water, more flow keeps the same gulps, a jump and the end of a silence sound like playing up to them, peaks below full scale, too many bubbles do not click and loud ones find a place, the same at every rate | 90% |
| `tuned_noise.rs` | Where the bands lie and how wide they are at every rate, the same loudness whatever moves, which bands give way, no tick when a parameter leaps | 90% |
| `additive.rs` | Where the partials lie and how strong they are at every rate, the same loudness whatever moves, which partials give way and when they come back, no tick when a parameter leaps | 90% |
| Each instrument | Its parameters at their ends, its modes, notes with changes | 90% |

**Integration tests**

| Scenario | Proves |
|---|---|
| The conformance tests on every instrument, with random notes and changes | All shared rules |
| False tones and missing harmonics over the whole range, with bends, unison and modulation | Clean tones |
| The same notes at five block sizes and with a snapshot in the middle of a taken voice | Exact attacks, exact state |
| A thousand notes at once | Giving way without a click, cost stays bounded |
| Eight sounds in mono against stereo | Unison |

Nothing is faked.

**Manual.** The owner plays and listens to eight sounds: bass, pad, lead, pluck, bell, piano, organ, drums.

## Build order

1. Voices, tables, envelopes, and the synthesizer with one oscillator, for the early slice.
2. The whole synthesizer.
3. The struck instrument.
4. The drum kit.
5. The piano.
6. Eight sounds, as parameter values in `examples/piece`. They belong to the piece and are not part of the public interface.

## Out of scope

- Playing recorded samples. It needs files and memory that loads while playing, and gets a design of its own.
- Files for presets that people make themselves. They need the format for saved values in [State and files](05-state-and-files.md).
- Arpeggios and other nodes that make notes from notes, beyond transposing and repeating.
