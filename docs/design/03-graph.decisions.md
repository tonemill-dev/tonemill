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
| 13 | What waits for a later reader is kept once, at its output | latency | Readers share it, and one that looks back further finds what is already there |
| 14 | A sent note keeps its place in the queue until its node hears it or goes | latency | The queue bounds the memory, and a full one refuses instead of dropping |
| 15 | The number of note events for each output belongs to the session | latency | The check of a graph counts the memory for them |
| 16 | A graph that needs more memory for its delays than the session allows is refused | latency | One wrong number in a node could take all memory |
| 17 | Events of 16 full control steps, and 256 changes of the transport, can wait behind latency | latency | Room for every step to be full would take far more, and hardly any music needs it |
| 18 | An event outside the time that a node was asked for goes to the nearest sample, and is reported | latency | No end of a note is lost, and the author learns of it |
| 19 | One node on each loop of old and new edges stays, if it hears notes and no sound. If there are several, it is the one with the lowest id | swap | Every such loop ends with the nodes that are exchanged, so one of them need not be. An instrument keeps its notes that way. A node that hears sound would for a moment play what neither graph has |
| 20 | Edits take three quarters of the queue at most | edits | Notes and values always find some room |
| 21 | A node hears once for everything that it stands still, and not for each parameter. Where the core is not sure, as with CV or during an edit, it says that something moves | nodes | To look at each parameter costs more than many nodes do besides. Saying that something moves when nothing does costs time, and the opposite would be heard |
| 22 | Which nodes on such loops are exchanged goes by the times of the edits as the control side plans them | swap | The same edits then give the same sound whenever they are sent, as long as they are in time. If something is late, a node too many can be exchanged, whose tail fades out |
| 23 | A new node goes on from the old one at each control step of its fade, and takes the higher level of both | swap | Once at the beginning, the level sinks again with the soft input. Once at the end, the fade is too loud and the gain jumps. A plain copy each time would take back what the new node has heard of a new instrument in front of it |
| 24 | Nodes for notes that change places are exchanged as well, and the edit keeps its sample | swap | Their notes end anyway when their edges go. An edit that waits for the next control step comes late, and what waits needs rules for all that is sent meanwhile |
