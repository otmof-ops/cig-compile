<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0010: Guesses in the generator: which are compiled, where a held one leaves, and how a profile comes in

- Status: accepted, 2026-12-20
- Issues: otmof-ops/cig-script#279 (decision (d)), otmof-ops/cig-script#256 (cig-cherry); #33 (the optimizer), #34 (stage D)
- Related: [0008](0008-native-code-on-the-vms-frame.md) (bodies, held registers, the one way out), [0009](0009-how-cig-cherry-runs.md) (amended here: what `cig-cherry` reads and compiles); `otmof-ops/cig-script`'s decisions 0003 (what a site records), 0005 (the sets), 0007 (the cache entry) and 0008 (the runtime's half of this decision)

## Context

[Decision 0008](0008-native-code-on-the-vms-frame.md) left speculation undecided: "types from a profile or from what the VM saw, with exits that give up a guess", and said the exit it built is the one they need. [Decision 0009](0009-how-cig-cherry-runs.md) made `cig-cherry` compile what the plan picks from the module alone: "It makes no guess and reads no profile." This record is where the guesses come in.

It is one decision in two records. **This one is the generator's half:** which guesses are compiled from which observed sets, where a held guess may leave, what the body does when it leaves, and how `cig-cherry` is handed a profile. **The runtime's half is `otmof-ops/cig-script`'s decision 0008:** what a leave is to the VM, how leaves are counted and given up on, and what a run keeps of a guess that failed. Each cites the other for every fact on the other's side.

Measured:

- **How stable types and shapes are on real scripts** (2026-11-25, cigo's thirteen commands; the figures are in `otmof-ops/cig-script`'s decision 0003). One observation at every arithmetic, index and method-call site (at an arithmetic site, one pair of operand types), at 98.6% of comparison sites and at 99.7% of call sites. Two shapes at 16% of field sites, and three at none: guessing the commoner shape is wrong at 2.7% of field executions, and guessing both is never wrong. One benchmark call site saw between three and eight callees.
- **What an unknown type costs a hot loop** ([decision 0008](0008-native-code-on-the-vms-frame.md), "A map's field, and the runtime for one instruction"). A value read from a field is of unknown type, so every `+` on it tests its operands and every result goes back to the frame: about fifteen machine instructions where a proven float takes one. `nbody` warmed executes 0.57 of its cold instructions (`otmof-ops/cig-script`'s decision 0007).
- **What a crossing costs** ([decision 0008](0008-native-code-on-the-vms-frame.md)). Leaving a body and entering it again is about 30 ns, and an instruction saves about 2 ns by being native.

And from the code:

- **A register is held in a machine register only when its type is proven** (`Mode::Promoted`, `held` and `is_held` in `crates/cig-codegen/src/body.rs`): an int, a float or a bool. It is written to the frame before anything else reads the frame (`sync`), and read back with its tag compared where its value comes from the frame (`read_back`). A mismatch there returns `Stop::Defect`, with nothing written.
- **An inline form on a register of unknown type tests its operands when it runs** (`Class::Guess` in `crates/cig-codegen/src/plan.rs`). Its fall back (`fall_back_here` in `body.rs`) asks the runtime's `quick` where the function has no captured cell, the instruction is one `quick` runs and the form is not proven, and then `again`.
- **`leave` returns `Stop::At(pc)`** after `sync` and `flush_steps`. `sync` stores every register the type pass holds before that pc.
- **A register the runtime wrote is stale in its machine register** until it is read back from the frame (`after_run`).
- **A resume point is a native instruction the interpreter can arrive at** (`resumes` in `plan.rs`): pc 0, a native instruction after one that is not native, a handler's entry. A loop that is native whole has none.
- **A function with a handler has every register as "anything"** at every pc (`crates/cig-codegen/src/types.rs`), so nothing in it is held. A register that carries a captured cell is "anything" at every pc too.
- **`cig-cherry bodies` reads standard input to its end as one module** (`src/bin/cig-cherry.rs`).

## The decision

### 1. Two kinds of guess

- **An operand guess** is compiled at an instruction whose operand stays in the frame: the inline form for the one type its site saw, behind a test of the tag. **Its miss asks `again`, and not `quick` first.** `quick` is not counted and reports nothing (`otmof-ops/cig-script`'s decision 0008, sections 1 and 7), so a stale guess it answered would pay a call at every execution, never widen its site's set, and be built the same again. An operand test compiled with no profile keeps `quick` first, unchanged. The guess does not leave on the miss itself: after `again` the body goes on. It returns only where the instruction raised or the runtime took the frame back, and that stop carries no mark.
- **A held guess** keeps a register in a machine register on its observed type, across instructions, as [decision 0008](0008-native-code-on-the-vms-frame.md) (section 5) keeps a proven one. It is the only guess that leaves the body.

Decision 0008's "proven, never guessed" stands for a body compiled with no profile. In a body compiled from one, the two are kept apart by what a failed check is: a proven register of another type is a defect in the type pass and returns `Stop::Defect`; a guessed one is a leave.

**A fact that rests on a guess is a guess too:** a type the pass derived through a guessed register, a scratch register judged plain under a guess. Where the body is entered and such a fact does not hold, the body leaves with the mark. `Stop::Defect` is for what is proven from the module alone. Today both checks return `Stop::Defect` where the body is entered (`read_back` and `must_be_plain` in `body.rs`), which after a leave would be an internal error where the tree-walker has none. The simplest build treats every landing mismatch as a leave in a body that holds any guess.

What the runtime does with a miss and with a leave is `otmof-ops/cig-script`'s decision 0008, sections 1 to 4.

### 2. The caps: which guess from which observed set

A site's record is what `otmof-ops/cig-script`'s decision 0003 (section 5) names. For an arithmetic, comparison or index instruction it is one observed set an operand.

- **An operand guess only where the observed set has exactly one tag.**
- **Otherwise no guess at the site.** The body's code there is what it is today. A site with no record gets none either (decision 0003, section 6).
- **A held guess is under the same cap, on the join of the sets of every site that reads the register:** one tag, and a tag a machine register holds today (int, float or bool).
- **Settled with the build (2026-12-20): "the register" is one value of it.** The lowering uses one register for values of other types in other statements. So the join is over the sites that read one **web** of a register: the definitions (an instruction that writes it, or the call, for what the frame holds at the function's start) that reach a common read, two that meet where the register is still read being one web. A method's record joins its receiver's set; a field's and a call's record hold no set, and the map and the callee they read are never held; a read with no record joins nothing. A definition the type pass proves a type of keeps the proof, whatever the records say (`webs` in `guess.rs`, `infer_with` in `types.rs`).
- **Settled with the box that weighs held guesses (2026-12-20): a web is held only where each of its definitions that is guarded reaches a recorded read on every way.** "A read with no record joins nothing" let a truthful profile hold a value its records never saw: in `for x in items { if type(x) == "float" { t = t + x } }` the add saw floats alone while the walk takes strings too, and the guard is where the value is written, so `x` held as a float failed on every string. Where every way from a guarded definition comes to a recorded read before the register is written again, every value it made in the recorded runs was seen. Two ways are not counted, a loop being taken to turn once it is reached: a counted loop's way past its turns, and a walk's end where the walk is first come to. The way out of a loop after its turns is counted, so a value a loop carries to its next turn and that is read with a record nowhere after the loop is not held. A definition the pass types from held operands is compared nowhere and is not asked (`held_webs` in `guess.rs`).
- **A register that carries a captured cell is never held on a guess,** as it is never held today.
- **No guess is made from a field's record or from a call's.** "What is not decided here" says why.

The cap is the measurement's: sites are stable, with one pair of operand types at every arithmetic site. **Across runs a site's sets join by OR** (`otmof-ops/cig-script`'s decision 0005, section 1), so while the profile is kept each build's view of a site is at least as wide as the last one's, and a site past its cap stays past it.

### 3. Where a held guess may leave

In two places, and both are instruction boundaries:

- **At a landing, before anything at it ran:** `Stop::At` with the resume point's own pc. A landing is where the body is entered: it reads the frame, the steps left and every register held at that pc (`body.rs`). A guessed register whose tag is not the guessed one leaves there, and so does any fact that rests on a guess and does not hold (section 1). Nothing has been written, so the frame is as the VM left it.
- **Just after the instruction whose result failed its guard,** with that instruction complete: `Stop::At` with the next pc. The result is in the frame, as whatever it is.

And two places it never leaves:

- **Never inside an instruction.** An inline form tests every operand before it stores anything ([decision 0008](0008-native-code-on-the-vms-frame.md), "What owns memory is asked for, and a loop over a list"; `put` in `body.rs`), and a guard is on a result or at a landing, so no instruction is ever half done.
- **Never in a function that holds a `try` or a burn.** No held guess is compiled there. A function with a `try` holds no register at all today: the type pass does not follow the ways into a `catch` or a `finally` ([decision 0008](0008-native-code-on-the-vms-frame.md), section 5). A function with a burn has no scratch registers for the like reason, that a compensation goes to code the pass does not follow (`plain_loops` in `body.rs`).

**And a way back in.** After a leave the VM runs the bytecode to the next resume point it reaches (`otmof-ops/cig-script`'s decision 0008, section 2), and a loop that is native whole has none today. A leave past a guarded instruction in such a loop would hand every remaining turn to the interpreter, for one miss that nothing would count twice. So **in a body that holds a guess, the first pc of every loop is a resume point where that pc is native.** Where it is not native, the first native instruction after it already is one. A leave inside a loop then hands the interpreter the rest of the turn of the loop it left in, and the body is entered again at that loop's first pc. **Amended with the build (2026-12-20): that landing compares every register the body holds there, read again or not, so the next turn is machine code only where each of them is of its type.** Where the value that failed, or one typed from it, is still in a register the loop's first pc holds on a guess, the landing leaves once more (a second counted miss) and the interpreter runs that turn too; machine code has the first turn that starts with those registers of their types. The answers are the bytecode's either way. A landing that compared only the registers read again would not leave there: that is for the box that weighs held guesses. **Amended with that box (2026-12-20): it is built.** In a body that holds a guess a landing compares the registers held at its pc that are read again before they are written, and no other. One that nobody reads is not compared: what the interpreter left in it, the value that failed among them, is no leave. Where its type rests on a guess and its place holds a value that owns memory, the runtime frees it there, after every compare, since the body's next write to it is a plain store. So after a leave inside a loop the next turn is machine code unless a register that is still read at the loop's first pc is not of its type. A leave outside any loop (an entry landing, a function's code before its first loop) hands it the code up to the next loop's first pc, or the rest of the call where no loop follows. The rule costs the body a landing for each loop, which a turn that stays native does not pass through.

### 4. What the body does when it leaves

A guess's leave is not `leave` as it stands. `leave` runs `sync`, which stores every register the type pass holds before the pc, and for a guess that is wrong twice over. After a guarded instruction the result's register counts as held at the next pc, but its place in the frame holds the real result: a store over it would destroy the value that failed (a string where a float was guessed) and never free it. And after the runtime ran an instruction, every register it touched is current in the frame and stale in its machine register until it is read back. So:

- **The body writes back every register whose current value is in a machine register, and only those:** the registers held on the edge into the leave, less the instruction's writes. **Amended with the build (2026-12-20): and of those, the ones that are read again.** A register nobody reads before it is written is stored at no way out of a body that holds a guess: not at a leave, not before a call of the runtime, and not where two ways meet at a pc that does not hold it (a temporary that is dead at a loop's first pc was stored there every turn). Its place in the frame keeps an older value, which owns no memory and which nothing reads. A body that holds no guess stores what it stored: with no profile the bytes are the same. None at a landing: nothing has been read there. None after a call of the runtime: what was held was written before the call. Each one written is a plain store: a held register's place in the frame never holds a value that owns memory.
- **Amended with the build (2026-12-20): "less the instruction's writes" is the guarded writes.** An instruction can write a guarded register and a register of proven type at once: `iternext` writes the item, which a guess may hold, and its count, a proven int that machine code leaves in a machine register. The count's current value is then in a machine register, so the principle above writes it back; left out, the interpreter would take the same item again. So a leave after a guarded instruction writes back every register held on the edge **except the guarded ones**, whose value the instruction left in the frame (`Emit::inline` in `body.rs`).
- **The register that failed is not written.** Its place in the frame keeps what the instruction left there, which may own memory, and the frame owns it as it owns every value.
- **`flush_steps` always:** the body's count of steps left goes to the context.
- **The body sets the mark** that tells the runtime this leave is a guess's (`otmof-ops/cig-script`'s decision 0008, section 5), and returns `Stop::At(pc)`.

**The rule that keeps `E515` exact.** A body counts a `steps` mark when it passes it, and leaves at a mark it cannot afford without counting it (`Op::STEPS` in `body.rs`). So a leave's pc is the guarded instruction or the one after it, and never a `steps` whose mark the body already counted. The interpreter, going on at that pc, then counts no mark twice and skips none.

What the VM takes from the context and the frame at a leave is `otmof-ops/cig-script`'s decision 0008, section 3. There is no snapshot to write: the body kept nothing the frame does not have.

### 5. What earlier runs' failures change in a build

A run keeps, for a site, its widened set; for a pc, a count of the leaves a held guess took there; and for a function, the resume points the give-up rule closed (`otmof-ops/cig-script`'s decision 0008, section 7). A build reads them:

- **No register is held on a guess across a pc whose count has reached a threshold.** The count is kept at the pc the stop carried, a landing's pc or the pc after a guarded instruction, and does not say which held register failed. So every held guess that can leave at that pc is dropped. The threshold is set by measurement when held guesses are built (the count is one byte and stops at its largest value).
- **Counts join by maximum across runs.** The threshold is met by what one run took, and a guess that fails once a run is not removed by the sum of many runs.
- **No guess in the code the body runs from a closed point to the next resume point:** the region whose misses closed it.
- **A widened set is under section 2's cap like any other.**

There is no schedule of retries, and no value of the build is mixed in. While the profile is kept, a build is never less careful than the last: sets join by OR and counts by maximum.

**As built (2026-12-22, otmof-ops/cig-script#339), in `crates/cig-codegen/src/marks.rs`.** The profile is format 2 of `cig_native::profile`, and the three things a run keeps are its marks: `left`, `closed` and `lost`.

| the profile says | the build |
|---|---|
| a `left` at a pc | no register is held on a guess across that pc |
| a `closed` pc, and the records give a guess in that point's region | the region with no guess |
| a `closed` pc, and no guess in its region | the region is the interpreter's: no machine code and no resume point there |
| `lost` is 2 | no guess anywhere in the function, and every closed region is the interpreter's |
| `lost` is 3 | no body |

- **The threshold is one window.** A `left` record is written for 64 leaves or more at one pc in one run (`otmof-ops/cig-script`'s decision 0008, section 7), and fewer are no record. So any `left` is past the threshold, and its count is not read.
- **"Across that pc" is every value of a register that reaches the pc and is read again** (`Web::across` in `guess.rs`). A landing there compares exactly those, and the guard after an instruction is at the pc its result is first held across, so every guess that can leave at the pc is among them.
- **A closed point's region is read from the bytecode, and not from a plan:** the innermost loop that holds the pc, whole; and for a pc outside every loop, the code from it to the end of the first loop after it, or to the function's end where no loop follows (`region` in `marks.rs`). The runtime counts a body's misses against the point it was entered at, so a closed point says that the code run from there lost, and not which instruction. "From that resume point to the next" would read the region from the build's own resume points, and those move with what the marks take: a region read from them could hand back to one build what an earlier build lost.
- **"A guess in its region" is asked of the records with no mark read:** a register they hold on a guess that is held across a pc of the region or written in it, or an operand guess at one of its pcs. A guess that fails at every turn leaves a `left` and a `closed` in the same run. Asked after the `left` was read, the region would look as if it never had a guess, and would go to the interpreter where one build without the guess is owed.
- **A region with no guess to drop goes to the interpreter at once.** A form compiled with no profile that closes its point is not put right by compiling it again. Its instructions get no inline form (a call and a return stay the VM's), so the plan can leave them or hold them in a stretch, and weighs what is left. Where nothing native then pays, the plan's own rule gives the function no body.
- **A mark at a pc the function does not have, or that starts no instruction, is nothing.**
- **What `cig-cherry` takes is what `cig` hands over,** a profile with no judging and no maker's name (`Profile::for_compiler`): the bytes an entry's recorded hash is of. A profile with one of the two is refused, and so is a profile of another format, with both numbers. `cig-cherry --versions` says the format it reads (`profile 2`).
- **What is held (`tests/marks.rs`, 2,000 pairs and more of a random profile and one grown from it, over the suite's scripts and generated programs):** a function with no body gets none; no value of a register is held that was not, and nothing rests on a guess that did not, but for the case below; an operand guess is new only where a register that is held no longer was held across the pc, and never in a closed region; a region with no guess and a region that is the interpreter's stay so. It holds for more marks and for wider sets.
- **One thing is new after a loss.** A value held on a guess is held no longer, because a guess left while it was held or because its site's set got wider. What had taken its type from that value, straight or through others, takes it from its own record then: a value may be held, or an operand tested, that was not. That is a guess no build made before, so it can lose in its turn. It is made under every mark the profile holds: nothing a mark took comes back, and three builds of a function that lost end it whatever the marks say.
- **What is not held, and what it costs.** The pcs that are machine code are the plan's answer, and the plan is asked again of what the marks left: where it made a body smaller it may find that another one pays (an outer loop around a region that is now the interpreter's). That machine code is new, and it is made under every mark the profile holds, so it has no guess, held register or region a mark took, though the marks were earned by another shape of body. And a record of a site no run had reached can give a closed region a guess it did not have: the region is then compiled once more, without that guess, where it was the interpreter's. Both end with `lost`.

**Amended (2026-12-22): `lost`, which this section did not have.** A function's record counts the builds of it that lost, 0 to 3: each was made from the profile as it then stood, and a resume point of the function was still closed under it (`otmof-ops/cig-script`'s decision 0008, section 7, has who raises it and when). A build reads it as the last two rows of the table: at 2 the function is compiled with no guess and every closed region of it is the interpreter's, and at 3 it gets no body. The reason is the one the study of exits gives (R10, section 4.3). A build is a function of its input, so nothing is built twice from one input. Within one module and one generator the input only grows: sets by OR, marks by union and maximum, `lost` by maximum up to 3. And the input is finite. So the chain of builds of a function ends, and three losing builds end it whatever the marks say: a function that loses however it is narrowed is given back to the bytecode, which is always right. There is still no schedule and no retry: `lost` is read like any other mark, and only an event outside the chain takes it away (the script's text changes, the generator changes, or the profile is swept).

### 6. How a profile reaches `cig-cherry`

This amends [decision 0009](0009-how-cig-cherry-runs.md), points 1 and 5.

- **`cig` hands it over on standard input, after the module,** in the canonical bytes of `cig_native::profile` (the module slice 3 of #279 adds beside the sets: `otmof-ops/cig-script`'s decision 0005, section 7).
- **`cig-cherry` still opens no file,** reads no environment variable and no clock, and holds no key. Its output is still a function of its input and its arguments: the profile is input.
- **The framing** (where the module ends and the profile begins, and what `entries`, which reads a script's text and no module, is handed) is to be written in the amendment to decision 0009, with the change that builds it.
- **With no profile it compiles what it compiled before,** byte for byte. Decision 0009's "It makes no guess and reads no profile" then still describes it, and the test that holds its bodies to `cigcompile build --stage c` stands.
- **A profile is a hint.** One that is stale, for another module, or wrong costs speed and nothing else: every guess is under a guard (`otmof-ops/cig-script`'s decision 0005, section 3).
- **The generator's version moves with this change.** It is this package's version, the generator crate's and Cranelift's (`cig-cherry --versions`), and it moves with every release. [Decision 0008](0008-native-code-on-the-vms-frame.md) (section 9) makes a change of the rule that picks bodies a change of it. The cache entry records it.

The cache entry records the hash of the profile it was built from. That is `otmof-ops/cig-script`'s decision 0008, section 8. This repository still never sees the entry's format (decision 0009, point 8).

### 7. `warm` still does not run the script

Decision 0009's point 6 stands. Until sampled profiles exist, the profile is a file the user names to `cig cherry warm`, exported from a run the user made (`otmof-ops/cig-script`'s decision 0008, section 9). Whether `warm` may train by running the script is not decided here.

### 8. A guess never leaves through a typed entry's site

A typed entry ([decision 0005](0005-what-goes-native-first.md)) runs a function whole, with no frame of the VM. It leaves at a site with an exit kind, and the VM raises there what the tree-walker raises (`otmof-ops/cig-script`'s decision 0007). That path only raises. No guess is compiled to use it: guesses are in bodies, which have a frame to go on in.

### 9. The compiler stays out of the run

Decision 0009's point 4 stands: `cig run` never starts `cig-cherry`. A guess that fails in a run is not compiled again in that run. What holds the loss to a rate there is the runtime's give-up rule (`otmof-ops/cig-script`'s decision 0008, sections 4 and 6). A wider build is made when someone runs `cig cherry warm` again.

## What stays exact

- **With no profile,** the bodies are byte for byte what they were, and [decision 0009](0009-how-cig-cherry-runs.md)'s exactness is unchanged.
- **Rule 3** (the step budget is exact). A leave's pc is never a `steps` the body already counted (section 4), and a mark the budget cannot hold is left to the interpreter, as today.
- **Rule 5** (every engine behaves identically). Every guess is under a guard, and a guard that fails hands the bytecode a whole frame at an instruction boundary. The differential suite holds it: with a body for every function, with every proven type checked, and with profiles that lie.
- **Rule 6** (deterministic cleanup; reference counting, no tracing collector). A leave writes back only values held in machine registers, which own no memory, so it frees nothing. The register that failed is not written: its place in the frame keeps what the instruction left there, which may own memory, and the frame owns it as it owns every value.
- **Rule 7** (only verified bytecode runs, and its bytes never change). `cig-cherry` verifies the module before the generator sees it (decision 0009, point 2) and writes no bytecode. A profile changes which form is compiled for an instruction, never the instruction.
- **Rule 8** (no memory is both writable and executable). The generator maps nothing. Its output is a section on standard output.
- **Rule 9** (`unsafe` only in the one audited crate for the job). `cig-codegen` denies `unsafe`, and reading a profile is plain data from `cig-native`.
- **Rule 10** (`cig` never links a compiler). The compiler is not in `cig`, and the profile reaches it as bytes.

## What it costs

- **With no profile: nothing.** The bodies are the same bytes.
- **A held guess** costs one compare a register at each landing that holds it, and one after each guarded instruction, as a proven register costs one compare where it comes from the frame.
- **A leave** inside a loop costs at most the rest of the turn of the loop it left in on the interpreter, and a way in again. Outside any loop it costs the code up to the next loop's first pc, or the rest of the call where no loop follows (section 3). A failed operand guess costs a call. It is not one crossing of about 30 ns. So a held guess that fails often is worse than the test it replaced. In a run the runtime's give-up rule holds it to a rate, and does not always close it (`otmof-ops/cig-script`'s decision 0008, section 4). Between builds section 5 drops it, once the kept profile carries the count.
- **Until the kept profile is built, a held guess's failures reach no build.** Between the box that compiles held guesses and the box of the kept profile, every run pays the same leaves under the same rule: the outcome `otmof-ops/cig-script`'s decision 0008 weighed and did not take, held for that stretch.
- **A miss of an operand guess made from a profile is a counted call of `again`,** where `quick` would often have been a cheaper call that nothing counts (section 1).
- **Every run of an entry pays for its wrong guesses again** until someone runs `cig cherry warm`. `warm` with no profile builds no guess, which is the way back from a profile that serves a script badly, while a profile is a file the user names. Once kept profiles exist, how one is cleared is decided with the kept profile (`otmof-ops/cig-script`'s decision 0004).
- **A landing more in the body** for each loop, in a body that holds a guess.
- **A site past a cap gets nothing from its profile.** It runs today's code.
- **The suite grows:** each script is also built from a profile, and from profiles that lie. A build with a body for every function is entered whatever its guesses do, so it can never show a give-up. The give-up is tested on a build the plan made from a profile that lies, with a floor of closed points. **Found with the build (2026-12-20): the suite has those builds (`DIFF_PROFILE=plan`) and holds every row of them; the count of closed points it cannot have yet.** At the pinned runtime a compiled program writes no line of its native code, and the line a warmed run writes (`CIG_INTERNAL_NATIVE_STATS`) has the steps the bodies counted and no count of the points the give-up rule closed. The floor the suite holds meanwhile is of the scripts with a build whose body holds the lied-about register as the lie says and runs a site that reads it as machine code. The floor of closed points needs the runtime to say the count.
- **The checks each change must pass:** bodies byte for byte with no profile, and zero differences from the tree-walker with one.
- **Two records for one decision,** to be kept in step.

## Weighed and not taken

- **A leave at a failed operand guess.** A leave costs the rest of the turn, or more outside a loop, where `again` runs the one instruction with a call and the body goes on. The operand stays in the frame, so there is nothing a leave would put right.
- **A leave inside an instruction.** The bytecode would have to go on from a half-done instruction, which needs the state before it: a snapshot. Operands are tested before any store, so the case is never made.
- **Held guesses in a function with a `try` or a burn.** An error and a compensation go to code the type pass does not follow.
- **A guess on a set of two tags.** The measurement found one pair of operand types at every arithmetic site, which is one tag an operand. A guard on two is more code for a case that was not seen.
- **A schedule of retries, with jitter from a value of the build.** It changes what is compiled for no measured need, and `cig-cherry`'s output would stop being a function of its input. Sets only widen, and counts only rise.
- **A path to the profile on the command line.** `cig-cherry` opens no file.
- **A fourth kind of stop for a guess.** `otmof-ops/cig-script`'s decision 0008 has it: every section and entry would be refused.

## What would change it

- **A workload wider than cigo whose arithmetic sites see more than one pair of operand types.** The cap grows, by measurement.
- **A measurement that shows the weakness of `otmof-ops/cig-script`'s decision 0008, section 4, costing a healthy loop or keeping a failing landing.** Then the runtime counts for each resume point, and section 5 reads a finer record.
- **A type pass that follows handlers.** A function with a `try` could then hold registers, and whether a held guess may leave there is looked at again.
- **A difference from the tree-walker,** with any profile, on any script. There is no acceptable number of those.

## What is not decided here

- **Whether `cig cherry warm` may train by running the script.** A training run burns what the script burns.
- **The policy for each CIG.OS profile.** otmof-ops/cig-script#256 describes three: Standard, cherry on; Hardened, only signed cache entries, with the signing key in the vault; Fortress, cherry off. Nothing here changes or decides it.
- **Tier 3** (otmof-ops/cig-script#256: a very hot function compiled with the optimizer, #33).
- **A guess on a field's shapes.** A shape's number is a run's own, so the shapes in a profile name nothing in the next run, and the field form compares a map's shape with the one cell the runtime learned for that instruction (`site` in `body.rs`). A guess of a shape has no target yet. The two shapes at 16% of field sites are what one would be built for.
- **A guess on a call's callee.** The record holds the callee and a mark (`Seen::Call` in `otmof-ops/cig-script`'s `src/vm/feedback.rs`), and nothing in this slice builds a form for it. **Amended with `callf` (2026-12-22, otmof-ops/cig-script#339):** a call of a `pull` that captures nothing is a `callf`, whose callee is in the instruction. Its record names that same function, never with the mark, and there is nothing to guess: this item is about `call` alone from here on. And section 2's "no guess is made from a call's record" has one consequence less at a `callf`: a `call`'s record keeps the web of the callee it read from being held, and a `callf` reads no register for its callee, so its record is of no web. The result it writes is held, like any value, on what its readers saw.
- **How the plan weighs a guess made from a profile.** Its figures for a form that tests its operands are estimates today. They are set again by measurement when this is built. **Settled for a held guess (2026-12-20).** The plan is made from the types the body is compiled from: an instruction on held registers is the proven form at the proven form's figure (measured: `a = a + b` on two held values runs 25.00 machine instructions a turn, on two proven ints 25.01), and each result held on a guess from the next pc on costs a guard (3 instructions: 1 unit) and a leave (756 instructions: 280 units) as often as a held guess is taken to fail, 1.4 in a hundred, at the share a failed guess counts. That rate is not measured here: it is the share of comparison sites that saw more than one type in the measurement the caps came from (`otmof-ops/cig-script`'s decision 0003), a count of sites and not of guards that pass, borrowed until a run's leaves reach a build. A nest of loops that holds a loop left to the interpreter is planned as with no profile, all of it: weighed with held guesses, `spectral`'s outer loops went native around their inner loop of calls and the program ran 1.26 of its cold instructions. A site whose record has more than one tag holds nothing and is weighed as with no profile. So a profile can change which loops get machine code, under the plan's own rule alone. An operand guess is weighed as the form with no profile is.
- **A guess from a method call's record** (the receiver's set and the method's slot). This record gives it no cap, so none is compiled.
- **`cigcompile build` with a profile** (#33). The profile's bytes are the same; what the build tool does with them is that issue's.
- **The blacklist and `E2383`** stay in otmof-ops/cig-script#256's phase 5.

## Done when

Slice 3 of otmof-ops/cig-script#279, in the order it is built. The boxes that are the runtime's are held in `otmof-ops/cig-script`'s decision 0008.

- [x] The profile has one byte form, which this repository reads through `cig-native` (`otmof-ops/cig-script`'s decision 0008, first box).
- [x] `cig __feedback` exports a whole run's record in that form (`otmof-ops/cig-script`'s decision 0008, second box).
- [x] `cig-cherry` takes a profile after the module and compiles operand guesses under section 2's cap, each with its miss going to `again`: with no profile its bodies are byte for byte what they were (the test that holds them to `cigcompile build --stage c` is unedited), the differential suite has zero differences with a body for every function and with a profile, decision 0009 is amended with the framing, and failed guesses a step are measured on cigo against those of a guess made from nothing. Measured on 2026-12-20: with a body for every function, cigo's thirteen commands fail 93.2 guesses in 1,000 of the steps the bodies count, from nothing and from a profile alike (the 1.4 a step first published counted only the steps a body counted at its return; the counts of bodies, entries and failures are the same). Every failure is at a site the cap gives no guess: a comparison and jump on strings (49.6%), a field (35.1%), a map read by a string (8.7%), a `+` of lists or strings (5.0%). The guessed code runs: with a profile made to lie at its number sites the misses rise by 39,086 at 40 sites, and the plan's bodies give 16 resume points up, the output unchanged.
- [x] `cig cherry warm` hands over a profile the user names (`otmof-ops/cig-script`'s decision 0008, fourth box): the suite's warmed runs load and match, and the 25 compute programs are measured warmed over cold. Measured on 2026-12-20 in instructions, with held guesses in the bodies: warmed 0.663 of cold at the geometric mean, warmed from a profile 0.648; over the 13 programs that keep native code 0.454 and 0.434.
- [x] The runtime counts a guess's leave and records a miss (`otmof-ops/cig-script`'s decision 0008, fifth box).
- [x] Held guesses are compiled: a profile that lies at each site in turn gives zero differences, with a body for every function and with every proven type checked; after a leave inside a loop the body is entered again at the loop's first pc, and runs the first turn that starts with every register it holds there of its type (section 3); a build the plan made from a profile that lies closes at least its floor of resume points; and `nbody` is measured warmed over cold against today's 0.57. Measured on 2026-12-20 and 2026-12-22: over the suite's own scripts 147 registers are held on a guess, 89 of them got a build whose profile lies about that one register (at most three a script), and 3,021 rows are the same and none different. The plan makes 8 such builds, and in 2 of them, of 2 scripts, the runtime closed a resume point; the floor is 1. `nbody` warmed from a profile runs 0.3929 of its cold instructions.
- [ ] Profiles come from ordinary runs (`otmof-ops/cig-script`'s decision 0008, seventh box).
- [x] The kept profile holds what a warmed run learned of its guesses, and a build reads it under section 5 (`otmof-ops/cig-script`'s decision 0008, eighth box). The generator's half, built on 2026-12-22: `crates/cig-codegen/src/marks.rs` reads the marks, `guess.rs` drops the held registers they take, `body.rs` compiles a closed region with no guess or gives it to the interpreter, and `cig-cherry` reads format 2 and says what each mark took in `--report`. The differential suite has builds from profiles with marks (`DIFF_PROFILE=marks`), and `tests/marks.rs` holds that no build is less careful than the last. Who writes the marks is `otmof-ops/cig-script`'s.

## Amended (2026-12-23): a site the plan is told of

Section 2 gives a site no guess where its record names a pair the generator has no inline form for (two strings at a `+`, a map at an index), and the body there is what it is with no profile: a form that tests its operands, fails, and calls the runtime at every turn. The plan went on weighing that form by its estimate, as if it held most of the time. Eight of cig-compile #139's fifteen loops were compiled so and ran 2.5% to 22.8% more instructions than their bytecode, until the runtime closed their point or for good (measured on 2026-12-22).

- **The plan reads those records.** Where each set of a site's record holds exactly one tag and the pair is one of seven, the site is weighed as what it is told to be (`Told` in `plan.rs`, `told` in `guess.rs`): `==` and `!=` on two strings; `<` and `<=` on two strings; `+` on two strings; `+` on two lists; a map read by a string; a map written by a string; a method whose receiver is a map.
- **Each has two figures of its own, measured** (`COSTS.told`; `docs/research/data/plan-costs`, "Measured on 2026-12-23"): the instruction left to the VM, and as machine code, which is the test that fails, the call of the runtime (`quick`, or `again` where `quick` has no answer) and the interpreter's work under it. As machine code each costs 30 to 149 units more than left, where a form that only may fail is weighed 8 to 12 units under the interpreter's instruction.
- **Nothing else changes.** No guess comes of it and the code of a site is the code it has with no profile, so `--rule every` builds the same bytes with the record and without. The plan may leave the site's loop to the VM, hold the site in a stretch, or keep it in machine code among enough other work: it is weighed, not barred. A record of two tags tells nothing, as it gives no guess, and with no profile nothing is told and the plan is what it was.
- **It is read from the records as they are, whatever the marks of section 5 took:** what a site's operands were is not undone by a mark, and a build with more marks is told the same.
- **Held:** `a_loop_whose_site_the_profile_says_no_form_covers_is_left_to_the_vm` in `crates/cig-codegen/tests/bodies.rs`, a loop for each of the seven with its record and without; the differential suite's `plan` side builds every script from its recorded profile under the plan's rule.
