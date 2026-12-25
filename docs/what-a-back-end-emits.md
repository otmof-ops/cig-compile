<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# What a back end emits

The whole of what a code generator for stage c has to give on a target before it can be that target's default ([#144](https://github.com/otmof-ops/cig-compile/issues/144), "Complete"). It is one list for every back end. The rows come from the contract with the runtime (cig-script's `cig-native`, interface 6, section format 2), from [#32](https://github.com/otmof-ops/cig-compile/issues/32), [#40](https://github.com/otmof-ops/cig-compile/issues/40) and [#38](https://github.com/otmof-ops/cig-compile/issues/38), and from the decision records named in them.

**How to read it.** "x86-64" and "aarch64" are Linux, and say what the Cranelift back end gives today: **yes**, **no**, or **n/a**. A back end that says **no** where Cranelift says **yes** is not complete there. A row that is **no** for both is owed by both, and holds no default back until it is made. The last column is what fails when the row is wrong.

**cig's own back end** ([decision 0011](decisions/0011-our-own-back-end.md)) gives on x86-64 what this list says Cranelift gives there, and makes the code there since [decision 0016](decisions/0016-our-own-on-x86-64.md): the differential suite and the tests named here run with it, and the suite with both. On aarch64 it makes code too ([#144](https://github.com/otmof-ops/cig-compile/issues/144), step O4), and `--backend own` chooses it there. Cranelift stays aarch64's default until decision 0016's four gates have been passed on that machine; what has been shown so far is the next section.

## cig's own back end on aarch64, row by row

The columns below say what Cranelift gives. This one says what cig's own back end gives on aarch64 Linux, by AAPCS64, and it is stricter than they are: a row is **yes** only where a test that names it has passed with cig's own code running, built for `aarch64-unknown-linux-musl` and run under `qemu-aarch64`. Every other row is **no**, and says which kind: *not made*, which is owed as it is by Cranelift, or *not shown*, where the code is there and nothing has run it yet. No aarch64 processor has run any of it.

Under all of the rows lies what holds the back end to the IR ([decision 0011](decisions/0011-our-own-back-end.md), section 3), in `crates/cig-codegen/src/ir/held.rs`: `our_own_does_what_the_ir_says` (random units against the interpreter: what they return, what they leave in memory, every call they make) and `what_was_wrong_once_is_right` (units written by hand, two of them for this machine: homes that lie further from the stack's top than one instruction says, and more arguments than there are registers for). Its instructions are held to GNU `as` (`every_instruction_is_what_an_assembler_makes_of_it`, 8,028 of them).

The tests of `crates/cig-codegen/tests/bodies.rs` and `generate.rs` build for the machine they run on with `BackEnd::auto`. They were run once with cig's own as aarch64's choice there: 152 of 152 pass and 14 of 14, a timing aside that is for a person to read. "`runs`" below is the 113 tests of `bodies.rs`'s module of that name, which loads bodies and enters them.

| | cig's own, aarch64 | shown by, or owed |
|---|---|---|
| M1 | yes | `the_same_input_gives_the_same_bytes_for_each_machine` writes the section, reads it back and compares; `runs` and `generate.rs`'s `runs` map and arm what was written |
| M2 | yes for typed entries, **no** for bodies (not shown) | `the_bytes_are_the_same_on_every_host` has its row, and the row holds on an x86-64 host and on aarch64 under qemu. Owed: a row for it in `bodies.rs`'s `EACH`, which `the_same_input_gives_the_same_bytes_for_either_machine_on_every_host` goes by, and `determinism` |
| M3 | yes | it leaves nothing to be told but calls of functions in the same code (`random_functions_have_code`, on any host); the bodies and entries of `runs` are joined, loaded and run |
| M4 | **no** (not shown) | the name is `BackEnd::generator`'s, the same for both machines. Owed: `versions_are_this_builds_constants` and `a_back_end_is_chosen_and_the_program_names_it` for an aarch64 target |
| E1 | yes | `functions_return_what_the_tree_walker_computes` |
| E2 | yes | `steps_and_depth_are_counted_mark_by_mark_and_call_by_call` |
| E3 | yes for that test, **no** for the suite (not shown) | the same test spends a budget and leaves with `Exit::Budget`. Owed: the budgets of the differential suite |
| E4 | yes | `what_cannot_give_a_result_leaves_with_its_site_and_its_operands` |
| E5 | yes | `a_function_whose_frame_is_over_the_bound_is_left_and_so_is_its_caller`; the frame it reports has the frame record in it |
| B1 | yes | `runs` |
| B2 | yes for that test, **no** for the suite (not shown) | `a_loop_entered_part_way_goes_on_from_the_frame_it_is_given`. Owed: `every`, which enters each resume point |
| B3 | **no** (not shown) | owed: the suite's journals and budgets, `every-checked`, audited builds |
| B4 | yes | `a_register_that_is_not_of_its_proven_type_is_a_defect` |
| B5 | **no** (not shown) | owed: recursion in the differential suite |
| B6 | **no** (not shown) | owed: every budget of every script |
| B7 | yes | the emitter's, the same for both back ends: every body of `bodies.rs` is its work |
| B8 | **no** (not shown) | the offsets come to it in the IR. Owed: `no_offset_is_taken_from_the_hosts_own_layout` (`tests/layout.rs`) on aarch64 |
| B9 | **no** (not shown) | it reports its frame, the frame record included, and the generator compares that. Owed: a body over the bound, for it |
| B10 | **no** (not shown) | owed: `tests/corpus/calls/` and `DIFF_CALLED_RANDOM` |
| G1 to G4 | **no** (not shown) | owed: the suite under `DIFF_PROFILE=seen,lies`, `each,plan`, `marks` and `some` |
| V1 to V3, V5 | **no** (not shown) | owed: audited builds and `DIFF_NESTED_RANDOM` |
| V4 | yes for that test, **no** for the suite (not shown) | `a_loan_that_does_not_hold_is_a_defect_of_an_audited_body`. Owed: `DIFF_NESTED_RANDOM` |
| V6 | yes | `a_store_over_an_owner_of_memory_is_a_defect_of_an_audited_body` |
| S1 | yes | the test runtime of `runs` writes over `x0` to `x17`, `v0` to `v7` and `v16` to `v31` in every helper |
| S2 | yes, by a function of the body's own | `what_is_in_machine_registers_stays_there_over_a_call_that_is_seldom_made`; its keeper saves `x0` to `x15`, `d0` to `d7` and `d16` to `d29`. Owed: the compute set's counts |
| H1 | yes | the loader's; `runs` maps its code from a file and arms it |
| H2 | yes, inline | `a_large_frame_touches_every_page`, for each back end, with pages of 4,096 bytes |
| H3 | **no** (not made) | owed as by Cranelift: `bti` at a function's start and at each way of a table, which is where its `blr` and `br` lead |
| H4 | **no** (not made) | owed as by Cranelift: the return address signed around the frame record |
| H5 | yes | every instruction it has is in the encoder's table, which GNU `as` assembles for plain ARMv8.0-A |
| H6 | yes, in every function | each begins with a frame record and keeps `x29` on it. Owed, as on x86-64: a test that walks through a body |
| D1 | **no** (not shown) | the interpreter's, at the instruction a body stops at. Owed: the error corpus on aarch64 |
| D2 to D4 | **no** (not made) | owed as by Cranelift |
| D5 | **no** (not shown) | not a back end's. Owed: `report_adds_lines_to_standard_error_and_changes_no_byte_of_standard_output` for an aarch64 target |

**What only an aarch64 processor can show.** The differential suite with `--backend own`, which needs `cig` and its loader on that machine and is where every "not shown" above ends; and the gates that are timings, which an emulator cannot give.

## 1. What it makes

| | what | defined in | x86-64 | aarch64 | held by |
|---|---|---|---|---|---|
| M1 | One native section for a module: the code, the entry, site, body and resume tables, the footer with the module's hash. One encoding, every reserved byte zero | `cig-native`, `format` | yes | yes | the section's reader and writer share one check; `cherry_bin` |
| M2 | The same bytes for the same input on every host, for either target | decision 0006 | yes | yes | `the_same_input_gives_the_same_bytes_for_either_machine_on_every_host`, `determinism` |
| M3 | Position-independent code with no relocation left in it: a body calls the runtime through its context, an entry calls entries of the same section | decision 0006 | yes | yes | the generator refuses any other relocation |
| M4 | Its name and version in what identifies the code: the cache entry's maker, a program's provenance, the run's record | cig-script's decision 0007, #144 | the compiler's bytes, and the back end by name in the entry, the program's record and the run's | the same | `versions_are_this_builds_constants`, `a_back_end_is_chosen_and_the_program_names_it`; in cig `a_back_end_is_chosen_and_the_entry_names_it` |

## 2. A typed entry (a function compiled whole for a row of argument types)

| | what | defined in | x86-64 | aarch64 | held by |
|---|---|---|---|---|---|
| E1 | The convention `u32 (Context*, const u64* args, u64* result)`: 0 and a result, or an exit's kind | `loader`, `format` | yes | yes | the loader's tests, `generate` |
| E2 | Calls of other entries as machine calls, counting `depth_left`; `Exit::Depth` at zero | decision 0005 | yes | yes | `steps_and_depth_are_counted_mark_by_mark_and_call_by_call` |
| E3 | A step taken at each mark, and `Exit::Budget` when it is not there | decision 0005 | yes | yes | the budgets of the differential suite |
| E4 | An exit names its site, and leaves the operands' own bits in `left` and `right`, a NaN's too | `format`, sites | yes | yes | `what_cannot_give_a_result_leaves_with_its_site_and_its_operands` |
| E5 | A frame of at most 4,096 bytes; a function that needs more gets no entry | `MAX_FRAME` | yes | yes | the generator drops it and says so |

## 3. A body (a function on the VM's own frame)

| | what | defined in | x86-64 | aarch64 | held by |
|---|---|---|---|---|---|
| B1 | The convention `u64 (Context*, u32 at)`: a jump to resume point `at`, and a stop | `loader` | yes | yes | `cig-native`'s loader tests, `bodies` |
| B2 | A resume point where the plan says one: after a call, at a loop a guess can leave, at the top. Every one of them can be entered with the frame as the interpreter leaves it | decision 0008 | yes | yes | `every` (each one is entered), `a_loop_entered_part_way_goes_on_from_the_frame_it_is_given` |
| B3 | `Stop::At(pc)` with the frame whole: every register that is read again is in its place, the steps and the nesting are current, and nothing of the instruction at `pc` has run | decision 0008 | yes | yes | the suite's journals and budgets, `every-checked`, audited builds |
| B4 | `Stop::Raised(pc)` as a helper gave it, and `Stop::Defect(pc)` where a register read from the frame is not of its proven type | `Stop` | yes | yes | `a_register_that_is_not_of_its_proven_type_is_a_defect` |
| B5 | The frame's address read again after every helper that can move it (`run`, `again`), and after no other | `Context::frame`, decision 0014 | yes | yes | recursion in the differential suite, which grows the stack under a body |
| B6 | The step budget exactly: a body stops at the mark that spends it, and the interpreter raises there | decision 0008 | yes | yes | every budget of every script |
| B7 | A machine form, a question to the runtime, or a stretch of the interpreter for **every** opcode, with no fallback for a new one | `ops.rs` | yes | yes | `answer` is a match over every opcode |
| B8 | The value's layout by the interface's constants, never by the host's own | `layout` | yes | yes | `no_offset_is_taken_from_the_hosts_own_layout` |
| B9 | A frame of at most 65,536 bytes | `MAX_BODY_FRAME` | yes | yes | the generator drops the body |
| B10 | A small function in the place of its call: nothing written before nothing can fail, and the whole call the runtime's where it cannot go on | decision 0017 | yes | yes | `tests/corpus/calls/`, the random programs that call (`DIFF_CALLED_RANDOM`) |
| B11 | Any other call in place, as the instructions of the function it calls: which call it is in is in the context before a helper is asked in there (`run_in`, `again_in`, `quick_in`) and before a stop in there, with that function's own pc; and its site cells are the ones the context's table has | decision 0018, `Context::within`, `Context::placed` | yes | yes | `tests/corpus/placed/`, the random programs (`DIFF_PLACED_RANDOM`), `bodies` |
| B12 | An argument that is lent: read where the caller has it, its bits shown to `quick` for one call and gone before anybody else sees the register, and a real copy before the interpreter runs an instruction that reads it or the body stops where one is read | decision 0018, section 3 | yes | yes | `an_error_in_a_call_in_place_is_raised_in_there`, `what_the_interpreter_runs_in_a_call_in_place_has_its_arguments` |
| B13 | A call through a value for the functions a profile saw there: a register's function is asked for once (`which`) and the answer kept until the register is written; a captured variable of a closure in a register is where `captured_in` says for as long as that answer holds | decision 0019, `Helpers::which`, `Helpers::captured_in` | yes | yes | `tests/corpus/through/`, the random programs (`DIFF_THROUGH_RANDOM`), `bodies` |
| B14 | A `push` onto the list where the script has it, with a value from where that is: the copies the bytecode makes for the call are left out where nothing could tell, and made on every way out between them and the call | decision 0020, `layout::PUSH_NOWHERE`, `PUSH_SHARED`, `PUSH_CONSTANT` | yes | yes | `tests/corpus/pushes/`, `what_a_push_adds_is_taken_from_where_it_is`, `what_a_push_left_out_is_made_where_the_bytecode_goes_on` |
| B15 | A field of a map whose shape is not the one its site met last: the row the site's cell and the shape share is looked at (`layout::way_at`), and the runtime asked when it is another's | decision 0020, `Context::ways` | yes | yes | `tests/corpus/shapes/`, `a_field_is_found_where_it_was_in_a_map_of_a_shape_met_before` |

## 4. Guesses

| | what | defined in | x86-64 | aarch64 | held by |
|---|---|---|---|---|---|
| G1 | A site guessed from a profile: one test of the tags, one form, and the miss is the interpreter's (`again`) | decision 0010, sections 1 and 2 | yes | yes | `DIFF_PROFILE=seen,lies` |
| G2 | A register held on a guess: its tag compared once where it is written, and a leave with every register put back and `LEFT_ON_A_GUESS` set | decision 0010, section 3 | yes | yes | `DIFF_PROFILE=each,plan` |
| G3 | What a profile marks as lost is not guessed again: a closed point, a register, a region | decision 0010, section 5 | yes | yes | `DIFF_PROFILE=marks` |
| G4 | A part of a script left out where it does not pay, and what called it still right | decision 0010, "What pays" | yes | yes | `DIFF_PROFILE=some` |

## 5. What lies in a list, a map or a captured variable

| | what | defined in | x86-64 | aarch64 | held by |
|---|---|---|---|---|---|
| V1 | A view of a list or a map is asked for once and stands until one of the events that end it | decision 0013, section 3 | yes | yes | audited builds compare each view |
| V2 | A nested access is one operation: tested whole before anything is written, and falls back from its first instruction | decision 0013, sections 1 and 5 | yes | yes | the random nested programs (`DIFF_NESTED_RANDOM`) |
| V3 | A way is named by what its index was computed from | decision 0013, section 2 | yes | yes | the same |
| V4 | A row a loop reads stays where it lies and is handed to its register before anything reads it there | decision 0013, section 6 | yes | yes | the same, and `a_loan_that_does_not_hold_is_a_defect_of_an_audited_body` |
| V5 | A captured variable is asked for once and read and written at its address | decision 0013, section 7 | yes | yes | the same |
| V6 | A value that owns memory is shared, freed and moved by the runtime alone; a number is not written over one before it is freed | decision 0008 | yes | yes | `a_store_over_an_owner_of_memory_is_a_defect_of_an_audited_body` |

## 6. Calls out of a loop that are seldom made

| | what | defined in | x86-64 | aarch64 | held by |
|---|---|---|---|---|---|
| S1 | The system's convention at every call of a helper: the stack aligned, caller-saved registers taken as lost | the target's ABI | yes | yes | the test runtime overwrites every caller-saved register |
| S2 | A call that is almost never made costs the loop no register | decision 0014 | yes, by a function of the body's own | yes, the same | `what_is_in_machine_registers_stays_there_over_a_call_that_is_seldom_made`; the compute set's counts |

## 7. The machine and the system

| | what | defined in | x86-64 | aarch64 | held by |
|---|---|---|---|---|---|
| H1 | No memory that is ever writable and executable: the code is bytes, and the loader maps them read and execute from a sealed file | cig-script's decision 0007, #40 | yes | yes | the loader's tests |
| H2 | A stack probe for a frame larger than a guard page | #40 | yes, inline | yes, inline | `a_large_frame_touches_every_page`, for each back end |
| H3 | A landing pad at every address reached by an indirect jump or call: `endbr64`, `bti` | #40 | **no** | **no** | **owed:** a scan of the section, and the program's property note |
| H4 | Return addresses signed where the system asks for it (PAC-RET) | #40 | n/a | **no** | **owed** |
| H5 | Nothing beyond the baseline instruction set unless it is tested for when the program runs | `isa.rs` | yes | yes | no ISA flag is set |
| H6 | Frame pointers kept, so a sampler can walk through native code | #38 | yes, in every function that calls one | yes, the same | **owed:** a test that walks through a body |

## 8. What a person sees of it

| | what | defined in | x86-64 | aarch64 | held by |
|---|---|---|---|---|---|
| D1 | An error's text, position and trace, the interpreter's own | #38 | yes, the interpreter raises it | yes | the whole error corpus, full text |
| D2 | A table from a machine address to a place in the script | #38, step 4 | **no** | **no** | **owed** |
| D3 | Symbols by a function's name in the script | #38, step 4 | **no** | **no** | **owed** |
| D4 | Unwind tables: DWARF, SEH | #38 | **no**, nothing unwinds through native code | **no** | **owed** with D2 |
| D5 | Why each function got the code it has, or none | decision 0009 | yes | yes | `report_adds_lines_to_standard_error_and_changes_no_byte_of_standard_output` |

## 9. The targets that load no native code yet

macOS on arm64 and Windows on x86-64 and arm64 run a stage c program's bytecode today, because `cig` has no loader there (otmof-ops/cig-script#349). Before a back end can be complete on one of them it needs everything above, and:

| | macOS, arm64 | Windows, x86-64 | Windows, arm64 |
|---|---|---|---|
| the C convention | Apple's: 16 KB pages, `x18` never touched | Microsoft's: four register arguments, 32 bytes of shadow space, `xmm6` to `xmm15` kept by the callee | Microsoft's, `x18` never touched |
| landing pads | `bti` where the binary asks for it | CFG or CET | `bti` |
| unwinding | compact or DWARF | SEH tables: a function without them ends the process at an exception | SEH tables |
| the code's place | inside the signed image | inside the signed image, or mapped with the policy allowing it | the same |

## 10. What it does not have to do

- **Raise an error, format one, or run a burn.** The interpreter does, at the instruction a body stops at.
- **Count a reference.** The runtime does.
- **Handle a `try` or an open burn.** A function with one holds nothing in registers and leaves such instructions to the interpreter.
