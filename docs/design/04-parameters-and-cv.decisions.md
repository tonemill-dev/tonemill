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
| 9 | Times moved by octaves, first values in the graph, what survives a changed setting, curves that come too late, withdrawing for one parameter, fades of CV edges, the depth as the gain of an edge, descriptions for given settings, data as a kind of setting, silence as a level, and the list of nodes for CV | design, owner to confirm | They came out of the reviews |
| 10 | A parameter states only a unit in which it can be moved: semitones or octaves for hertz, octaves for seconds and quarter notes, otherwise its own. A Bézier way to or from silence follows the ratio, as a linear one | design | Found while building it |
