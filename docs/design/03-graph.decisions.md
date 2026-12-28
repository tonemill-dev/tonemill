# Graph: smaller decisions

| # | Decision | By | Why |
|---|----------|----|-----|
| 1 | Edits move with the latency, time decides which graph a message reaches, a replacement begins with its own values and a changed setting keeps them, what ends notes, no edit waits for another, how CV is read between control steps, the latency of a loop counts outside it, edges go with a removed node, sinks that start and stop by edits, inputs that a node only listens to, types that ask for whole control steps, transport changes come with their sample, all sinks are lined up, notes cannot loop, clearing is an edit, 64 note events for each output and step | design | They came out of the prototype |
| 2 | Fades last 10 ms and follow an S whose gains add up to one | owner | Old and new are mostly the same sound, which then keeps its level. A tone that is switched off within 5 ms leaves -91 dB above 6 kHz, with a straight line -62. For a bass that is removed alone, 10 ms are softer. Curves and values that are sent are not edits and keep their times |
| 3 | The audio side keeps nodes in fixed places, and an edit names the places that change | design | Handing over all of 3,066 nodes took 367 µs, naming what changes 4 µs |
| 4 | An edge with gain 1 between equal layouts is read without copying | design | Most edges are like that |
| 5 | The core marks where sound begins, and does not ask resting nodes | design | Asking 3,000 resting nodes each step doubled the time |
| 6 | Curves and parameters are computed from the clock, not from the last value | design | A node that rested would otherwise begin at an old value |
| 7 | A fade counts as running until the audio side reports its end | design | So no edit is ever prepared for a graph that is no longer there |
| 8 | Values that are not numbers are looked for in every output | design | Took 4 of 44 µs for 60 filters. One such value would silence a whole mix |
| 9 | Resting is decided at the end of a control step | design | Decided at the end of a call, it changed the sound with the block |
| 10 | An instrument that already hums above -100 dB loses the attack of a note at the moment of the edit | edits | Nothing tells its hum from its note. Without a fade the hum would begin with a click |
| 11 | A sink fades in at the start of a core, but follows the rule for edges when an edit adds it | edits | Two paths that are exchanged with their sinks would otherwise dip |
| 12 | Effects that come one behind the other with an edit for each let the sound dip, by 2.5 dB for two at the same sample | edits | Each hears the one before it fade in. In one edit nothing dips, and that is what an application should send |
