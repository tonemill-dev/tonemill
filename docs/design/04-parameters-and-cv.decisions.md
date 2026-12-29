# Parameters and CV: smaller decisions

| # | Decision | By | Why |
|---|----------|----|-----|
| 1 | A value that is sent reaches its goal at the end of the control step in which it applies | design | A straight line of one step avoids a corner within the step |
| 2 | The S-shape is the polynomial 3x² - 2x³ | design | Cheap, exact at both ends, and the same everywhere |
| 3 | The control points of a Bézier way must lie between its ends in time | design | Otherwise the curve could have two values at one time |
| 4 | A time is moved by octaves | design | Twice as long and half as long are equal steps for the ear. A time of 0 stays 0 |
| 5 | A plain value sent for a parameter that CV replaces is kept and shows again when the edge is gone | design | Nothing that was sent gets lost |
| 6 | Whole numbers, choices and switches take no CV | design | A node can turn CV into them where that makes sense, such as a step sequencer |
| 7 | An exponential way through zero is refused if both ends are known, and is linear if only the start turns out wrong | design | Playback never stops for it |
| 8 | Repeating parameters are numbered from 0 | design | As the inputs that repeat |
| 9 | Times moved by octaves, first values in the graph, what survives a changed setting, curves that come too late, withdrawing for one parameter, fades of CV edges, the depth as the gain of an edge, descriptions for given settings, data as a kind of setting, silence as a level, and the list of nodes for CV | design | They came out of the reviews |
| 10 | A parameter states only a unit in which it can be moved: semitones or octaves for hertz, octaves for seconds and quarter notes, otherwise its own. A Bézier way to or from silence follows the ratio, as a linear one | design | Found while building it |
| 11 | A slow oscillator restarts with notes only when it is switched on, and then does not follow the bars | control | As in the synthesizer. Notes that arrive without that switch would undo the bars |
| 12 | Where a slow oscillator has to leap, because the music jumps, a note restarts it or another wave is chosen, it goes over within 2 ms | control | A jump of a cutoff or a pan clicks. The steps of its waves take as long |
| 13 | After its length has moved, a wave that goes by chance glides to the levels of the bars within one more cycle | control | Otherwise the same place in the music would sound different after a jump |
| 14 | An envelope starts anew with each note from where it stands, and falls once all notes have ended | control | One envelope for all notes. Instruments have their own for each voice |
| 15 | The attack and release of a follower move the level, and not its decibels | control | From silence, no number of decibels leads up |
| 16 | Every unit goes into a plain number by a scale and an offset, and silence counts as -300 dB there | control | A follower gives decibels, and a cutoff is moved by a signal without a unit. No scale and offset make a finite number of minus infinity |
