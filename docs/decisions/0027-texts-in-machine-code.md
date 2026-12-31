<!-- SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile) -->
<!-- SPDX-License-Identifier: CC-BY-4.0 -->

# 0027: Texts are compared and loaded by machine code

- Status: accepted and built, 2026-12-27; amended 2026-12-28 (sections 1, 3 and 5) and 2026-12-30 (section 3)
- Issues: otmof-ops/cig-script#388 (S5, experiments E3 and E24)
- Related: cig-script's decision 0029, section 9 (how a text lies), [0025](0025-machine-code-looks-for-itself.md), [0026](0026-one-plan-for-a-module.md)

## Context

Whether two texts are equal was the interpreter's to say. From machine code that took 490 instructions, where the bytecode takes 106. A program that reads text does little else: in `json` four comparisons with one character each made up four of every five trips to the runtime.

## The decision

### 1. A text of the program is a number in the code

`x == "true"` compares the length and then the bytes, both written into the code. The bytes are read from the end: the last eight, or four, two, one, whatever fits the text without reaching past it. A text of five to seven bytes is read as eight, which takes in the upper bytes of the length in front of it. Those were compared already, and they're zero.

There's no mask, and nothing behind a text is ever read. It holds for texts of up to 32 bytes. A longer one is loaded and compared like any other.

The bytecode loads a text of the program in front of a loop that uses it, so a loop goes on with it in a register. Such a text is read where the function begins, as the numbers of a function are made there. So the loop knows which one it is, and has its bytes in the code. The bytecode may come into the loop from outside, and is asked whether it brings the same block, which it always does.

Often only the loop is machine code: a function that runs once, and every script's own code. The bytecode has loaded everything in front of the loop then, and the body finds it in the frame. Which registers have a constant there is read from the bytecode, going through it once: whatever every way to the loop loads last, less what a turn writes. So the loop knows its texts all the same, and its numbers too, such as the step of a loop that counts.

### 2. Any other two are compared where they lie

One block is equal to itself. Otherwise the length, then the last eight bytes, then the words before them from the front. Texts of one length that differ mostly differ near the end or in their only word.

### 3. Any two values that own memory

Two kinds are never equal, and one block always is. Two functions, builtins or modules that aren't one aren't equal. Only two lists or two maps are left, and what's in them is the runtime's to compare.

**It is asked with the two values and nothing else** (cig-native's `compares`, interface 15; amended 2026-12-28). It changes nothing, runs none of the script's code and looks at no frame. So nothing is written home for it, and what machine code knows and holds stands behind it. Before, the runtime ran the whole instruction, and each time counted as a guess that failed. After 64 of them the way into the machine code was closed for the rest of the run, though nothing had been guessed. That took every `if here == [x, y]` in a loop out of machine code, and every sort by a name.

The order of two texts is asked the same way. Where two values have none, a text and a number say, the answer is that a script has an error there, and the bytecode raises it. That's no guess that failed either.

**Beside a text of a single byte the order is known** (amended 2026-12-30). Such a text stands in the program (`c >= "0"`), or a character that was read is one (section 5). The other one's first byte says which comes first, or that it has none. Where the two bytes are the same, the longer text comes behind. It's two loads and two compares, whatever the other text says and however long it is. Beside a text that isn't one, the script has an error: the body leaves for that, and that's no guess that failed.

### 4. A text of the program goes into a register

The function's row says where its constants are. The register gets one holder more of the constant's block, and lets go of what it had.

### 5. A character of a text is the runtime's own text of it

`s[i]` is a text of one character. The runtime has one such text for each character of one byte, 128 in a row, and hands out that one each time. The context says where the row lies (cig-native's `letters`, interface 15). So where every character of `s` is known to be a byte, the byte at `i` is the place in the row, and `s[i]` is what lies there. One question is asked for all of it: whether `i` is a place in the text, each character is a byte, and there is a row. Nothing is made, and nobody has to hold what comes out, since the row does.

Everything else is the runtime's, in code that seldom runs and comes back: a text that nobody has looked at yet, one with other characters, a place that is counted from the end, and one that isn't there. The runtime reads a short text whole when it's asked for one of its characters. After that the text says what it is, and machine code asks no more.

**A byte that the runtime gives is the row's text too.** So it's lent like the ones that machine code finds: the holder that the register's place had is given back, and the code goes on where it was, with the byte known. Any other character is a new text, which only that place holds, and the code goes on with it in the block's second version. There the byte is known as well: 256.

The row is made when a program first takes a text apart. A program that never does so pays nothing for it, and until then the context has no row.

**The byte stays known.** A text of one character is compared with one of the program's by its byte, and with another character too. One that takes more than a byte has 256 in that place. In UTF-8 it comes behind every text that is one byte, so `c >= "0" and c <= "9"` holds or not by the numbers alone. Only two characters that both take more are asked as texts. Where ways come together and each brings a character, its byte comes along, so a blank from one way and `s[i]` from the other are still compared by their bytes.

`s[i] += v` is an error, and the read says so. The bytecode has two instructions behind such a read that do nothing. That's how it's known here, and it goes to the runtime.

### 6. A text in quotes is put together with no frame

(Since 30 December 2026.) `"${name}: ${n}"` had the runtime run the one instruction, and for that the frame had to stand, with each part in it. Now the parts that lie in registers go along in registers of the machine's, up to three, lent, and with them the number of the function and of its list of operands (cig-script's decision 0048, interface 18). That list says what stands between them. In a function that is written where it's called the lists have other numbers, and the runtime is told the function's own.

What comes back is a text for certain, which nobody asks again. A text of more parts goes the way it went, and so does `t = "${t}..."`: the runtime makes `t` longer where it lies, and has to have the register for that. (That a register holds no text is known often enough, though. Then the form looks the same and nothing grows: [0046](0046-machine-code-looks-into-texts.md), section 6.) A loop that does nothing but make a text with one to five parts takes 0.77 to 0.97 of the cycles it took, and 0.88 to 0.97 of the instructions.

**The plan makes nothing for a text's sake.** Most of the time goes into putting the text together, which is the same function either way. A text with one or two parts takes 80 to 94 cycles in machine code and 75 to 94 on the bytecode, and some 50 instructions more. For half a day the plan took it for as good a bargain as `t.contains("x")`. So loops that do little but write a line became machine code, 8% more of it in everyday programs, and nothing ran faster. A loop that throws a text in each turn even took 1.3 times as long: its body was left and entered again each time.

### 7. A text that grows is handed over

(Since 31 December 2026.) A loop that writes a page adds a piece to it in each turn: `page += "<td>${x}</td>"`. Machine code puts a piece behind a text by itself where the block has room for it, as far as it can say without the allocator's sizes: up to the next multiple of 16 bytes. A cell of a table is longer than that. So nearly every piece had a frame stood up for the runtime's sum, and before that a text was made of its parts, and let go of right behind it.

Now the runtime is handed the page itself, with the holder that the register's place is, and gives back what became of it (cig-script's decision 0048, section 4). It needs no frame for that. The register's place gets the new address and lets go of nothing. Before that, whoever was lent the page from there gets a holder of its own, since the text may change under it now.

**The parts go straight behind it.** `"<td>${x}</td>"` and the sum behind it are two instructions of the bytecode. Where nothing else reads the text between them, the first one hands over the page and its parts, and the second one has nothing left to do. That needs a page that is known to be a text and lies in its place, two parts at the most that aren't constants, and that no way leads to the second instruction but the one through the first.

A row of a page with two such pieces takes 0.70 of the cycles it took.

## What it gives

`json` took 1.15 times the cycles of its bytecode. With 0026 and this it takes 0.62 of them. The other eleven programs don't change, and neither do the 25 of `bench/compute`: they hardly compare texts.

Section 5: `json` takes a text apart by its characters, and asked the runtime for each. With all that was amended here on 2026-12-28, and the lists of [0036](0036-machine-code-fills-what-the-runtime-makes.md)'s section 6, it takes 0.57 of the cycles it took. A loop that counts the words of a text by its characters takes 0.06.

## What was considered

- **One helper that compares two texts.** A call costs more than most comparisons do.
- **Interning, so that equal texts are one block.** Every text made would have to be looked up, and most are never compared.
- **Loading a constant only when somebody reads it.** The comparison doesn't, so the load could go. A body that leaves in between would have to go back to it. It's the next step here.

## How it's held

- Every length from 0 to 9 and nine more up to 40, with every byte changed in turn, with and without the mark that says a text is one byte a character, in every shape a comparison has, against the VM's own `equals`.
- Every pair of kinds of values, equal and in order: the runtime is asked once where it has to be, and nothing else of it.
- `tests/corpus/walk/what-the-runtime-compares.cig`: lists and maps that are alike, that differ, and that hold themselves; texts of every length around eight and sixteen bytes, sorted; and what has no order, caught in a loop. `tests/steps.tsv` says how many steps of it machine code counts.
- `tests/corpus/walk/in-order-with-a-text.cig`: texts before, at and behind one of the program's, of a single byte and longer ones, each way round, as a value and in an `if`; what isn't a text, caught in a loop. And with a machine for each pair (`runs/orders.rs`): whom the runtime is asked about, and that an error leaves the way in open.
- The holders of a constant and of what was in its register are counted after a load.
- A constant of a function in place is that function's, not the caller's of the same number.
- A loop goes on with a text of the program: entered with that block it runs to its end, and with another block of the same text it leaves. Where the loop alone is machine code, it knows that text too, but not one of two that two ways load, nor one that a turn changes.
- Characters of one byte and of more, against each other and against texts of none, one and more bytes, equal and in order, each way round: the answer is the runtime's, and it is asked only where neither is known to be a single byte.
- A character: each place of texts of 1 to 300 bytes is the row's own text, with one holder more. Texts that nobody has looked at, others than ASCII, no row, a place from the end and past it, and what is added to go to the runtime. An audited build holds each byte that the runtime gives to the row. `tests/corpus/walk/one-character-of-a-text.cig` has the same for whole programs. A family of random programs (`letters`) takes texts apart that grow, get shorter and get other characters while it does.
- `tests/corpus/walk/a-text-goes-behind-another.cig`: a page that grows by one to five parts, by itself among them, held by a list, a field, a variable and whoever called, in a `try` that raises between two parts, and where two ways lead to one sum. The random programs that look into texts do the same (`DIFF_SOUGHT_RANDOM`).
- Six mistakes planted in section 7, and the generator's tests see all of them. Three had got past the first tests: another way leads to the sum, the sum is of something else, and nobody tells whoever was lent the text. Each has a test now (`runs/growing.rs`).

## What would undo it

Texts that aren't one block of bytes behind their length: ropes, or short ones inside the value itself.
