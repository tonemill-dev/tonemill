# Instruments: smaller decisions

| # | Decision | By | Why |
|---|----------|----|-----|
| 1 | Tables have 16 points for each harmonic, at least 4,096, and are read with four points | design | False tones stay below what the profile promises. With 8 points they do not |
| 2 | The tables of all built-in waves are made in advance, at less than a megabyte for each | design | A change of the wave never waits |
| 3 | The lowest held note gives way last | design | It carries the harmony, and its loss is heard most |
| 4 | A fading voice takes 5 ms | design | Short enough not to blur a new attack |
| 5 | Partials that decay are computed in `f64` or brought back to their exact size from time to time | design | In `f32` their decay is wrong at high rates |
| 6 | Kits follow General MIDI | design | Every keyboard and drum pad sends it |
| 7 | The filter of a voice computes at the rate of the voice, and its drive at that rate or above | design | One way down for all voices, and curves that are closer to analog ones |
| 8 | Voices at twice the rate, with filters of minimum phase on the way down and so no latency, eight times under modulation with a held pitch, whole control steps for the synthesizer, tables held by the node type, the tail for a flood of notes, targets of pressure and timbre, what is a setting, chance that follows from the time of a note, spare places for all voices, the limits for modulation | design | They came out of the reviews and measurements |
| 9 | Not measured: drive and ring modulation behind the tables at twice the rate, modulation of waves other than the saw beyond single cases | design | The tests of the build order do it before a promise is published |
| 10 | A held note stays alive at a sustain of zero, decay and release take at least 1 ms, an attack can take no time, the instrument chooses who gives way | design | A slow oscillator that touches zero ended every held note. Shorter releases click |
| 11 | Pink noise ends its slope near 10 Hz | design | Otherwise almost half of its power lies below what can be heard |
| 12 | The synthesizer works in stretches of any length | synthesizer | Nothing in it needs whole control steps, so a loop may cut them |
| 13 | A flood of driven notes, one for each sample, takes longer than a control step | synthesizer | Each note that gives way is computed to the end of its fade at once. A limit would bring back clicks |
| 14 | Slow to pitch reaches an octave | synthesizer | With two octaves, all vibrato lies at the very start of the control. CV reaches further |
| 15 | Struck sounds and drums were compared with recordings, and none of those is in the repository | struck, drums | The files of numbers name those that bars, tubes, the piano and the skins follow. The ear decides what is left. Constants say what they do to the sound, and tests hold what is heard |
| 16 | A flood of strikes, hundreds within 10 ms, takes longer than it sounds | struck, drums | Each voice that gives way is computed to its end. Nobody plays it, and a limit would click |
| 17 | Presets are in `tonemill-nodes`, behind a feature that is on by default. Each has a permanent id beside its name, and nothing else of it is permanent | owner | They are easy to find and cost nothing where they are switched off. A graph holds a copy, so values can get better. A name can turn out to be wrong, or be translated, and that is only possible while nothing depends on it |
| 18 | All strikes on a cymbal share its partials and its wash | drums | A cymbal takes hundreds of partials. With a set for each strike, a busy beat nearly filled a control step, and one buffer with a finished sound would make all strikes the same. A real cymbal is one plate too |
| 19 | Breath multiplies the slope of the voice | synthesizer | Noise that is added beside the tone is heard as a second sound. On the slope, higher harmonics get more noise for their level, as in a flute |
| 20 | Breath is bent, and its range ends at -10 dB | synthesizer | The edges of a saw would otherwise leap far above the note. A range can grow later, but not shrink |
| 21 | The width of breath follows the pitch, with a second low pass at the pitch | synthesizer | A low, dark tone hides no hiss far above it, and the breath then sounds like a bad recording |
| 22 | Notes with frequency modulation or a ring begin in a movement without a constant part | synthesizer | A high-pass turns a sudden constant part into a thump, and one fixed start would make repeated notes the same |
| 23 | Each movement is a parameter of its own, named by what moves and what is moved | synthesizer | Each has a unit, a range and a sentence. A free list of sources and targets takes more parameters, and none of them says what it does |
| 24 | The filter envelope also moves modulation and oscillators, and there is no third envelope | synthesizer | A strike that settles does so in all of its parts at about the same time |
| 25 | Noise does not go past the filter | synthesizer | Breath lies behind the filter already, and a hiss at the strike would need an envelope of its own |
| 26 | Tones are over at -100 dB, and what rings along at -120 dB | piano | With -80 dB soft high notes break off |
| 27 | The parameter is the sustain pedal, and the type is the piano | design | Another pedal can come later, and an upright can become a setting |
| 28 | How loud the other strings ring along is a gain behind them, and not on what sets them in motion | piano | Turning it down also quietens what rings already, as one expects of a level. What sets them in motion is the business of the pedal |
| 29 | The voices whose filter envelope bends go through a control step in parts | synthesizer | The peak of a fast envelope lies between the ends of a step, and lines from end to end miss it. A line that goes through the peak alone would do for a cutoff, but the decay behind it bends as well, and pitch, modulation and levels would each need the same. Envelopes that go slowly cost nothing more. If all voices went in parts because of one, a note among many held ones would take several times as long |
| 30 | How slowly own partials build up is a list beside that of the partials | struck | A fourth number for each partial could not be told from the first one of the next, so lists of three would no longer be read |
| 31 | What a note loses by partials that build up is made up for by its other partials too, as far as the mallet of its strike excites them, and at most by 12 dB. The knock stays as it is | struck | Otherwise the swell would be a volume as well. A soft strike excites little that builds up. If it were lifted like one with the usual mallet, it would come closer to a hard one than without any swell |
| 32 | The times of build-up go with the square of the swell | struck | The step from none to a little is heard more than one between long times. So steps of the parameter are about as far apart to the ear |
| 33 | The node `noise` keeps its loudness whatever its parameters say | noise | Otherwise each of them would be a volume as well, and movement would swell and fade |
| 34 | The bends down of the node `noise` stay where they are, and only the shares of a sum move | noise | Filters whose frequencies move can leap or ring. Shares go in lines from one end of a control step to the other |
| 35 | Left and right share the lows of the node `noise` below 200 Hz | noise | Lows that differ get lost in mono, and brown noise is nearly all lows. Two simple filters that add up to the whole keep the power at any width |
| 36 | The node `noise` has no presets | noise | An application that shows presets plays them with notes, which it does not hear. The documentation shows one use |
| 37 | The cuts of the node `noise` glide, and the level acts behind them | noise | A high cut that opened at once would let out white noise with the gain that suited what little was left before |
| 38 | Two simple low-passes in a row shape a band of tuned noise | tuned noise | With one, the skirts of low bands reach far into the highs and hiss. More would cost as much again for what nobody hears |
| 39 | A band is never wider than its pitch in hertz | tuned noise | Around a low note it would reach below 0 Hz and rumble |
| 40 | The high cut of tuned noise is a gain for each band | tuned noise | A filter behind the bands would shape next to nothing within one, and cost more. The gain follows each note, so its loudness can be made up for |
| 41 | A ringing band is 0.3 Hz wide, and there is no parameter for it | tuned noise | It swells within some seconds. Narrower ones stand still, and wider ones tremble |
| 42 | Which bands give way is looked for when a note starts and four times a second. Of two that are equally strong the lower one stays | tuned noise | One that gives way fades within about two seconds, so more often would not be heard. The lower one carries the chord |
| 43 | A sine and the noise that it carries are two tools | tuned noise | A second sine close by is a level and a phase that move slowly as well, so the same sines can carry it |
| 52 | Partials given one by one sound with the material *own*, together with those of the list, and begin at silence | struck | A material of its own beside *own* would be a second word for the same thing, and a rule for which of both wins would be one more to learn. With all at silence, a node without them sounds as if they were not there |
| 53 | Partials of the parameters begin in step with any other within a tenth of a semitone, and so do those that the chord moves together. Two of a list do not | struck | Otherwise two could cancel each other, and those that beat slowly would begin with a hole. In a list, whoever writes it decides |
| 54 | The high cut counts from the pitch of the note up, and what it takes away is not made up for | struck | With a fixed frequency, high notes would vanish behind a low cut. If a note were made louder at its strike for what the cut takes, it would leap up by tens of decibels when that opens |
| 55 | Partials of the parameters do not give way to those of other notes | struck | They fade by themselves, and tuned to the chord they hardly meet |
