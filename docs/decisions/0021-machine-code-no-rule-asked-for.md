<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0021: Machine code that no rule asked for

- Status: accepted, 2026-12-25
- Issues: otmof-ops/cig-script#339
- Related: [0010](0010-guesses-in-the-generator.md) ("What pays": the rule of volume), [0008](0008-native-code-on-the-vms-frame.md) (the plan); cig-script's decision 0023 (the runtime's half: when a try is asked, how a run times it, the profile's mark)

## Context

`cig-cherry --auto` compiles what pays by a profile's volume ([0010](0010-guesses-in-the-generator.md)). The rule is a model. What it wrongly takes, cig's runs find: they are timed with the machine code and without it. What it wrongly refuses nobody found, since there was no machine code of it to time.

With a body for every function, one of 51 measured programs runs in 0.94 of the time the rule's choice gives, and others get 1.3 to 1.6 times slower. So the rule's "no" is mostly right, sometimes wrong, and only a run can tell which.

## The decision

### 1. `--try <I>`: one function's body, whatever pays

`cig-cherry entries|bodies --auto --try <I>` answers as it does without `--try`, and the answer holds the body of function I as well:

- **the body the plan gives, where the plan has one for it,** made as for a frame that waits ([0008](0008-native-code-on-the-vms-frame.md), `--running`): with a way in at the first pc of each native loop, so that a run can have it off for a turn and on again;
- **the body `--rule every` gives otherwise.** Its ways in are the bytecode's own, every loop's head among them.

It gets **no typed entry.** A typed entry cannot be left for a turn.

**Everything else in the answer is what it is without `--try`.** A body's code names nothing outside itself, so the bodies are laid side by side again and each keeps its bytes; those after the new one lie further on. Taken out again, the answer is the one without `--try`, byte for byte, and a test holds it to that.

A function that is compiled already is not compiled twice, and the answer is the one without `--try`. An index the module has no function for is refused with status 3, as `--running` refuses one. `--versions` has the line `try 1`, and `--report` a line `fn<I> try: ...` that says which body it is, or why there is none.

### 2. A trial's answer is read from the profile

A function whose record says that a trial found its machine code faster is compiled whatever the rule of volume says:

- with everything the plan has for it, **typed entries included.** As a root of the rule it stays whatever its figures are, and it pays for the whole: the script counts as paying where such a function is kept;
- with the body `--rule every` gives, where the plan has nothing for it.

**No other stage of a trial is read.** A function a trial found no faster, and one that was never tried, get the same answer.

### 3. A model that is wrong on purpose

`--model none` and `--model all`, with `--auto`, for tests. The help does not name them.

- `none`: nothing pays, but the function `--try` names and those a trial found faster.
- `all`: everything pays, and a function the plan gives nothing gets the body `--rule every` gives.

They are how the two halves of what corrects the model are held: cig has to find the machine code a model refused, and to give up the machine code a model wrongly took (`tests/learns.rs`).

## What stays as it was

- The answer without `--try`, without a yes in the profile and without `--model` is byte for byte what it was.
- No file of the code generator changed: the bodies are made by what made them, and chosen and laid out in a module of their own.

## What it costs

- **`--try` of a function the plan has a body for:** that one body.
- **`--try` of one the plan has nothing for:** the module's bodies under `--rule every`, of which one is kept. Nothing asks for one function's body under that rule alone.

## Weighed and not taken

- **A typed entry for the function to try.** It is what gains the most, and a run cannot leave it. Once a trial said yes, the ordinary build has the entry.
- **Leaving the try's body out of the report's totals.** It is in the section, and the totals count the section.
- **A body at the end of the code, so that no offset moves.** An entry's rows lie in function order, end to end.

## What would change it

- **The rule's figures.** A yes that a trial finds is a figure that was wrong (otmof-ops/cig-compile#150 has one).
