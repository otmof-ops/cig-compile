# Changelog

All notable changes to CigCompile. The format follows Keep a Changelog; the
project follows semantic versioning.

## Unreleased

- **Two numbers are asked once which they are** (otmof-ops/cig-script#388; decision 0060). In
  `if a == b { .. } if a < b { .. }` the second comparison asked both sides again whether they are
  ints or floats, and two floats took the long way for two numbers of any kind. Two ints and two
  floats go ways of their own now, and the next comparison has a version for each. What a small
  function gives as -1, 0 or 1 isn't compared again behind its call. And a value that lies in the
  frame as well is taken along in its register from block to block. Sorting 3,000 numbers by such
  a function takes 0.93 of the cycles with ints, 0.88 with floats and 0.96 with both mixed, and CD
  of Are We Fast Yet 0.94. A loop that looks for the largest of a list of floats out of a JSON text
  takes 0.56, and one that looks for the two largest 0.48.
- **A list of one kind is read where its numbers lie** (otmof-ops/cig-script#388; decision 0057). A
  list whose items are all whole numbers, all floats or all bools has them as such since interface
  23, eight bytes each or one, with nothing in front that says what they are. Machine code knows by
  what a program puts into its lists which of them do, and one comparison answers whether there is
  such an item and what kind it has. Where nobody can tell it's made a list of values once, in
  front of the loop, and the loop is what it was. A list out of a JSON text has values from the
  beginning. Sieve of Are We Fast Yet takes 0.80 of its cycles, Queens 0.86, two tables of numbers
  multiplied 0.82, and the sieve of `bench/compute` 0.56. `map` and `filter` put each number where
  it belongs at once.
- **Lists of a few items have a benchmark of their own** (decision 0057, section 11). One of these
  takes a few tens of cycles from its making to its end, so what it costs shows in no larger
  program. `bench/small` has 38 programs of a few lines that each make, hand over or read such a
  list in every turn, and `pairs.py` sets two builds beside each other. With numbers as such they
  take 0.946 of the cycles in the mean where `cigcompile` builds them, and 0.941 under
  `cig run`.
- **A float that is only moved goes through an integer register** (decision 0057, section 9). One that
  was stored a moment ago came back five cycles later than a whole number does. Neighbors that
  change places in a list of floats take 0.39 of the cycles.
- **What is added to a number is one** (decision 0057, section 8). A sum of a number and something
  of which nobody knows anything is a number or an error, so what holds such a sum needs no holder
  and no question whether it owns memory.
- **A function keeps its machine code where another way reads the same value out of something else**
  (otmof-ops/cig-script#388; decision 0036, section 10). In `y = z.f; x = y.l; z.f = null` nobody has
  `y` but the field, so `x` is held by itself before that gets something else. If the function put `y`
  into a list on another way and read it from there, machine code took it for that list's on every
  way. It found out when `y` went, left for the bytecode each time, and after a while nobody entered
  it any more. A loop that calls five small functions, one of them like that, takes 0.50 of its
  cycles now. None of the 47 programs that are counted changes.
- **A script's first run waits less for its compiler** (otmof-ops/cig-script#388; decision 0051).
  What a compile runs of `cig-cherry` lies side by side in a release now, what the training never
  ran lies apart, and both programs bring the pages that they correct by one call. `cig-cherry`
  starts in 0.76 of the time and `cigcompile` in 0.69. A compile takes 0.95 of the cycles, the
  system's among them, and holds 2 MB less, which is 0.84 of its memory. That goes for the Linux
  releases on x86-64 and aarch64. And the names of their functions are packed there, as cig's are:
  `cigcompile` is 23.6 MB and was 27.6, `cig-cherry` 18.9 and was 22.3.
- **Functions call each other for less** (otmof-ops/cig-script#388; decision 0056). What every
  function needs, where its registers are, how many steps are left and the record of its call, has
  the same registers of the processor in all machine code now, on x86-64 and on ARM, and nobody
  saves them. A call hands them on by leaving them where they are. A return and a way out write
  nothing for the runtime that it can find out by itself. Of Are We Fast Yet, List takes 0.87 of
  its cycles, Permute 0.88 and Towers 0.84, and machine code is 0.95 as long. This needs a
  runtime of `cig-native`'s interface 21.
- **Loops jump less** (otmof-ops/cig-script#388; decision 0056, section 6). Machine code lay in the
  order it was made in, and a loop whose question stands at its end jumped over what lay between in
  each turn. A block lies behind the one that goes on in it now. A turn takes just the steps that it
  needs, also where a `snuff` in the middle of it would take more.
- **A loop that counts some of what it goes over waits for less** (otmof-ops/cig-script#388; decision
  0050, section 4). In `for b in xs { if b { n += 1 } }` the answer chose between two sums, and the
  next turn waited for the choice. Now the answer is the number that is added.
- **A variable that only such a function shares lies in its register** (otmof-ops/cig-script#388;
  decision 0058, point 5). `total` in `each(xs, pack(x) { total += x })` belongs to two functions,
  so the bytecode has it in a block of its own. Where no value is made of the function, nobody
  else can reach it, and machine code has it in a register of the machine's. The same holds for a
  function that is written in the call of a list's `map` or `filter`, which was no walk in place
  at all if it wrote to a variable. Such an `each` over eight numbers takes 18 cycles instead of
  62, and its loop by hand 13 to 15. A `map` over eight numbers with a function that counts takes 696
  instructions where it took 6,274. A function that adds up with an `each` of its own takes 0.38 of
  the cycles it took, since its body begins where the function does.
- **A walk that a script writes itself costs what its loop costs** (otmof-ops/cig-script#388;
  decision 0058). `each(xs, pack(x) { .. })`, where `each` is the script's own, made a function,
  copied the list, and called through a value for each item. Now the call goes in place with the
  function that is written in it, up to three deep. Nobody makes a value of that function if
  nobody reads one, and the loop walks the list itself where the function writes to none. A
  walk over eight numbers that adds up takes 62 cycles where it took 356, and Havlak of Are We
  Fast Yet, which has twelve such walks, three quarters of its cycles. Where a body stops in the middle, the
  runtime makes the functions that the bytecode has there. This needs a runtime of `cig-native`'s
  interface 22.
- **A function that is made a plainer way says so.** Where the back end finds no register for some
  instruction of a function it gives it up, and the function is made the older way: right, and
  slower wherever it goes, and nobody heard of it. Its line in `cig-cherry bodies --report` says that
  now, and why, as it does where a function is longer than a body may be. In the test suite one that
  is given up is an error, on x86-64 and on ARM, as it has been where the generator itself refuses
  one. And the three that are too long are named in a list.
- **A value doesn't outlive the variable whose place it is in.** In a loop, variables that are never
  wanted at the same place share a register, and whose lives those are is known before any code is
  made. On x86-64 a value that was written to a variable could go on in that one's place, where its
  own register was wanted or where ways met, for longer than anybody asked for the variable. Then
  two were wanted in one register. The back end refused the function and made it once more with a
  register for each variable alone, which is right and slower. Two random programs had such a
  function, and no script of the suite. Now a value only goes on there if the variable shares its
  registers with nobody. The 36 programs that are counted take as many instructions as before.
  - The tests hold every function to what is known of its variables' lives, behind each step, and
    not only where two collide. (Internal.)
- **A walk in a function that was handed to another gives each frame its own function.** In
  `fold(xs, [], pack(a, x) => a + [x].map(pack(y) => some(y)))` the walk goes in place, and the
  function around it does too. Where `some` had to stop in the middle, for a text where a number was or
  for an error, each call around it got a frame. The one around the walk calls nobody itself, so
  nobody had kept its function, and the frame had another one: a wrong result, or `call depth
  exceeded 4000`. It was so on `main` since decision 0044, and in no release. Of 153 small programs of
  this shape 77 went wrong, and none does now.
- **A build from a profile of runs that came to a part of the script** (`DIFF_PROFILE=part`): the
  recorded profile without a third of its sites. In the suite a script's runs come to all that the
  next one does. With other data the next run goes where none has been, and there a build goes by the
  text beside code that goes by what the runs met. Pull requests and the nights have it now.
  (Internal.)
- **What a register had goes when it gets something else, also where that's seldom.** In
  `if len(kept) > 1000 { kept = kept.slice(500) }` machine code kept the old list until the next one
  came, many turns later: a loop's head knew that some turn writes the variable, and left what it had
  for the next one that does. So a program that cuts a long list now and then had it twice. Now only
  what every turn writes waits for the next turn. What it costs is 1.0002 of the instructions, in
  the mean of twelve programs.
- **`[0].repeat(n)` makes one list, whatever `n` is** (otmof-ops/cig-script#388). Machine code asks for
  the literal's list with room for all that it's to have, and did so where the number stood right
  behind it. A count that is worked out came after the list, which had room for one, and was made a
  second time for the others. cig works such a count out first now, where the one item is a
  constant, and machine code takes the count from wherever it is. A loop that makes rows of a
  computed length takes 0.79 of its cycles, and Storage of Are We Fast Yet 0.97.
- **`cig-cherry` says who it is in 2 ms and not in 13** (otmof-ops/cig-script#388, cig-script's
  decision 0015). Its answer to `--versions` ended with a hash of its own file, by which `cig` tells
  a compiler from the launcher in front of it. `--versions --file <MARK>` names the file that was
  started, by its length and times, and where that's the one that answers it says `image started`
  and reads nothing. The first run of a script on a machine waited for that hash, while `cig` took
  the same one beside it.
- **What a script still reads no longer goes when it makes a function** (decision 0036, section 10).
  In `p = tree.to[0]`, where nobody keeps the tree and a function of its own has it in a list, `p`
  hangs on the tree alone. If the next function was made just when cig looked for what holds nothing
  but itself, the tree went, and `p` with it, and the program read freed memory. A script written
  for it shows that on a heap that fences what is freed, with such a look at every function. None
  did at the pace at which cig looks by itself. Now a body holds what may hang on nothing else while
  the runtime makes a function. And `p` hangs on what it was read out of on the way the program
  has come: a list that only another branch puts it into, and reads it from, doesn't hold it here.
- **What a `finally` has written is known behind it, wherever it goes on.** One that is more than 256
  expressions, or has a function in it, is one block for all who come into it. The generator knew
  that a `try` leads into it, and not that its catch does. Where the interpreter ran a catch and a
  `finally` in one go, the machine code behind them went by what the catch had left. Only a build
  from a profile in which the function has lost its machine code twice does that, and a random
  program found it. And two passes had the variables as they were in front of the `finally` where a
  `break` goes on behind it. No program is known that went wrong by either.
- **The bench gate counts allocations, and looks at memory in eight layouts.** It gave `--alloc` a
  path from where it stood, and a benchmark runs in a folder of its own, so nothing was found there.
  The cell has said `-` on every pull request since there is a gate, and nobody noticed. The path is
  a whole one now, and a `bench --alloc` that counts nothing at all fails. It counts the compiled
  programs too, and the most bytes that a program has at one time: an exact number, which the gate
  holds to 10% over `main`'s. What a program holds of its own is another matter. Where its blocks
  come to lie hangs on lengths as small as that of its own path: `json` held 12.9 MiB in folders of
  some lengths and 14.7 in others, on one and the same build. So the gate's rounds are eight, each
  in a folder of another length, and a difference has to show in all of them. (Internal.)
- **Each kind of a night's random programs has its turn** (`DIFF_MINUTES`). There are twenty-five
  kinds by now, and a program is built some forty ways. On 29 December nine of the twelve parts on
  Linux ran into their limit of 80 minutes, and on the 31st none of the six on x86-64 got past the
  first seven kinds. Now the suite takes one of each kind after the other, begins no new one after 55
  minutes, and says how many each kind had. One that had none is an error. (Internal.)
- **A loop that empties what it has gathered keeps its `map` in place** (decision 0044). With
  `word += c`, then `word = none` and `xs.map(pack(x) => …)` in one turn, what the register had before
  was still waiting in its place when the walk began. Nobody can leave a walk between two calls, and
  letting go of something may need that. So the generator made the function the older way: right,
  but with a call of the runtime for `map`. Now what waits goes in front of the walk.
- **A build that audits itself no longer stops for nothing.** Where a way that seldom runs goes into
  a loop, what lies in several registers that nobody reads any more goes with one question. The way
  out behind it still took those places for full. Nobody read them, and no build that ships was
  wrong. A night's random programs found it. And where two ways out share a block, that one looked
  at a bool that only the first of them had been told. Such a function got no body in an audited
  build. Only a profile that says where guesses have failed leads there, and the nights had no
  builds from such a one. Now they have. And an audit has one small function look
  through all the registers that own nothing, where it had asked for each of them on the spot:
  `cig-orchestrator`'s audited build had come to more than the 64 MiB that a program may have, on
  aarch64. On x86-64 it takes 39 where it took 60. (Internal.)
- **Who knows the answer goes past the question** (otmof-ops/cig-script#388; decision 0055).
  `if a and b`, and a small function that says yes or no, put their answer into a register, and all
  ways came together where that is asked. Machine code goes on where its answer leads now, and what
  only one of the ways had found out isn't lost. Which character a value is, is looked up once,
  however many it's held against. Json of Are We Fast Yet takes 0.95 of its cycles, and Queens 0.92,
  since a loop's registers go to what most of its blocks ask for.
- **A loop that reads an item from the end keeps its machine code** (otmof-ops/cig-script#388;
  decision 0041, section 2). An item that every turn reads is read in front of the loop, and if its
  index counted from the end, the body left there: `for i in 0..n { s += xs[-1] }` ran as bytecode
  from its 64th call on, or from its 64th turn. A script had it back with its third run, and a
  program that is compiled once never did. Now such an index is worked out in front of the loop. And
  a list that has no such item is an error of whoever asked for it: it's no longer counted as a
  guess that failed, unless a `try` in the loop takes it and the next turn asks again.
- **A value that moves takes its holder along** (otmof-ops/cig-script#388; decision 0054). A list,
  a map and a text say how many places hold them, so one that went from a place to another was
  counted up for the one and down for the other. Where machine code sees both, nobody counts: two
  items of a list that change places, the first record of a chain that goes in front of another
  one, and what one function gives and the next one puts away. Towers of Are We Fast Yet, whose
  disks are such chains, takes 0.62 of its cycles.
- **The interface is 20** (otmof-ops/cig-script#388, cig-script's decision 0036). How much room a
  list has lies in four bytes, twelve bytes further on. In front of it there's a length each for
  whole numbers, floats and bools that lie in a list by themselves. No list has any yet, and machine
  code is the same but for the place where it reads the room.
- **A function that a script makes on the way costs much less** (otmof-ops/cig-script#388;
  decision 0036, section 10), like the one in `rows.filter(pack(r) => r.id == wanted.id)`, and
  each function of an object that is made with its own. The runtime looked for what such a
  function captures in a frame, and first stood up every call that machine code had made since
  somebody last looked. Now machine code hands over what is captured, and no frame stands for it.
  An object with two functions, made, used and let go of, takes 0.61 of the cycles, a function
  over a map that one call gets 0.79, and Havlak of Are We Fast Yet 0.77. This needs a runtime of
  `cig-native`'s interface 19.
- **Records that are written one below the other are known by their keys** (decision 0032). Where
  the maps of more than four literals came together, a field was looked for in each place of the
  code by itself. Literals with the same keys count as one now, up to sixteen of them. `nbody` of
  `bench/compute`, whose five bodies are five literals, takes 0.70 of its cycles.
- **A function keeps its machine code when something comes that no build could foresee**
  (otmof-ops/cig-script#388, decision 0047, section 3). Machine code leaves when a guess fails,
  and the next build is made without that guess. But some ways out hung on no guess that could be
  taken away. So the next build left as well, and after two that had lost the function had no
  machine code any more. That hit a trie whose nodes count, a cache that knows its size (any map
  with both computed keys and fields), a function that takes whatever has a length, and a loop
  over records that are read from JSON one by one. What a script printed was right. A trie of
  4,000 words did 18% of its steps in machine code from its second run on, and does all of them
  now, for 0.86 of the cycles. Found by loops that ask one such thing in each turn, run four
  times in one home. The tests hold what a script's fourth run does in machine code now, for all
  the programs that they count the steps of (`tests/runs.tsv`). And where a function has lost its
  machine code once, the next build doubts whatever the compiler reads in the program's text, so
  that a wrong reading of it costs one build and not the function.
- **What stays the same in a loop is read once** (otmof-ops/cig-script#388; decision 0053). A field
  that every turn reads is read in front of the loop, with its kind and the shape of its record,
  where the loop writes no field of that name. If it holds a list, so are the place of the items
  and how many there are, and the list has its say in where a loop that counts stops. A call that
  only some turns make costs those turns: they ask anew where their ways come together, and the
  others ask for nothing. NBody takes 0.86 of its cycles and Queens 0.91.
- **A register goes where it saves a read** (otmof-ops/cig-script#388; decision 0052). A processor
  reads three words a cycle, and a loop over lists does little else. In a loop that has none inside,
  what a turn reads of the frame gets a register that is left, an address and a word that was just
  written first; what only a way out asks for gets none. A matrix product takes 0.91 of its cycles
  compiled and 0.84 from a profile, NBody 0.96.
- **Twice a number is a sum** (decision 0052). It runs over for the same numbers as the product, in
  a third of the time. The way down a heap goes by it, and a script that finds its ways through a
  graph takes 0.97 of its cycles. Twice a float is one as well, bit for bit: Mandelbrot takes 0.90.
- **A question that only chooses is no jump** (otmof-ops/cig-script#388; decision 0050).
  `if heap[child + 1].n < heap[child].n { child += 1 }` is a coin toss, and a processor that
  guessed wrong starts again some twenty cycles later. Where the order of two words that this turn
  has read says what a few variables get, or a `true` or `false` does, both are made and the answer
  takes one of them (`cmov`, `csel`). What a loop remembers stays a jump, as in
  `if x > most { most = x }`: there each turn would wait for the last one. A script that finds its
  ways through a graph takes 0.87 of its cycles, the sieve of `bench/compute` 0.92.
- **A compile does less for the same machine code** (otmof-ops/cig-script#388; decision 0034).
  What is known of a module's functions is worked out once and not in each round of planning, and
  who reads a register next is looked up where the rest of the function was searched. The back
  end has each kind of its lists in one piece of memory, and works out whose lives meet only for
  the variables that a loop wants registers for. What an everyday script's first run waits for
  takes 0.85 of the cycles, and the build of cig-orchestrator's script 1.39 seconds for 1.70.
- **A loop that counts stops where its shortest list does** (otmof-ops/cig-script#388;
  decision 0049). `for k in 0..n { total += a[i][k] * b[k][j] }` asked in each turn whether there
  is such an item. The least of the limit and of the lists' lengths is worked out in front of the
  loop, and the turn that has no item, if there is one, is the interpreter's. It holds where every
  turn reads the list at the loop's index and nothing in the loop changes its length, and where
  the loop begins with an int that's known not to be below zero: a number, another such loop's
  index, or a sum or a product of those. Two tables that are multiplied take 0.95 of the cycles.
- **A release of the compiler is built from a profile of its own work**
  (otmof-ops/cig-script#388; decision 0051), as cig is. It's built with counters, compiles
  every script of this repository, is built again from the counts, and has to give the same
  machine code as before. A script's first run waits for `cig-cherry`, and that takes 0.94 of
  the time.
- **A script that sets keys gets machine code for that loop under `cig run` too**
  (otmof-ops/cig-script#388; decision 0008). What the plan reckons for a key and for the order
  of two texts, where a profile names them, was measured before machine code did those by
  itself. So it left a loop to the bytecode that a compiled program has as machine code. All
  such figures are measured again (`docs/research/data/plan-costs`). `maps` of `bench/compute`
  runs all of its steps in machine code, where it ran 56%.
- **A key that was asked for is still known where ways meet** (otmof-ops/cig-script#388;
  decision 0028, section 6). `if not m.has(k) { m[k] = [] }` and `m[k].push(x)` behind it
  looked for the key twice, and does it once now. So it does where the key is a field, as in
  `groups[order.customer]`: what is known of `order` stays known behind the write to `groups`.
  The code asks whether the two are one map, and only then forgets it. An everyday script that
  puts orders together by customer looks for 7,892 keys where it looked for 12,892.
- **A build from a profile holds what the runs met, and the rest is the bytecode's**
  (otmof-ops/cig-script#388; decision 0047). Every block of a function had a second version, for
  whatever comes. Where the runs met one kind of thing at an instruction there's none now, and
  machine code goes back to the bytecode with any other. If it does so often, the next build has
  the second versions. A profile's build has 0.86 of the machine code, and the first run of a
  script takes 0.93 of its time over 27 programs: Towers and CD of Are We Fast Yet two thirds,
  NBody three quarters. `cigcompile build` makes what it made.
- **A guess that failed at an instruction isn't made there again** (otmof-ops/cig-script#388;
  decision 0047). A build from a profile held no register to a kind any more where a guess had
  failed, and asked the same of the instruction's own operands. A script that multiplies two
  tables, in which one number of a thousand is an int, left its machine code 60,000 times a run
  in every build. Now the second build leaves nowhere, and the script takes 0.80 of the cycles.
- **A value is made where it stays, and a turn asks at its end**
  (otmof-ops/cig-script#388; decision 0048). Two variables with a copy between them are one, a
  variable is written behind the step that makes the value, and a loop asks at the end of a turn
  whether there is another one. A way that does nothing but write a variable is no jump there and
  back any more. On x86-64 a register that a way needed for something else isn't loaded again
  for whoever comes behind it. Fifteen programs take 0.97 of their cycles and 0.93 of their
  instructions, two tables that are multiplied 0.91 of the cycles, Bounce and List of Are We
  Fast Yet 0.93, a way through a graph 0.94 and a table of text 0.95.
- **An object gets its fields without the runtime** (otmof-ops/cig-script#388; decision
  0039, section 7). `o.x = v` for a field that `o` hasn't got puts the value behind the last
  one, where the place in the code has met such a map or the map was made in the same
  function. A `{}` gets room for the fields that the code behind it writes. An object of eight
  fields that are written one after the other takes a tenth of the cycles, one of three
  0.17. This needs a runtime of `cig-native`'s interface 18.
- **A list that is full asks for room and nothing else** (otmof-ops/cig-script#388; decision
  0036, section 9). `xs.push(v)` had the runtime do the whole instruction where there was no
  room, and went on in its second version. A list that gets nine numbers one by one takes 0.61
  of the cycles. This needs a runtime of `cig-native`'s interface 18.
- **Machine code looks for one character in a text by itself** (otmof-ops/cig-script#388;
  decision 0046). `t.replace("&", "&amp;")`, `t.contains(",")` and `t.find("=")` ask the
  runtime no more, but to put a new text together, to count characters that take several
  bytes, and to look through a text of over 384 bytes. Nor do `t.starts_with("#")` and
  `t.ends_with("\n")`. A `replace` that finds nothing gives the text it was given, and that
  is most of them: one takes 11 to 16 cycles where it took some 40. An everyday script that
  writes a page and escapes each text in it takes 0.87 of its cycles. And
  `"${a + b}."` is put together without a frame where the text takes the place of the number.
- **A text gets longer without a frame** (otmof-ops/cig-script#388; decision 0027, amended).
  In `page += "<td>${x}</td>"` a text was made of the parts, had a frame stood up for it
  to go behind the page, and was let go of. Now the runtime is handed the page and puts the
  parts straight behind it. And `s += more` asks for no frame where `more` doesn't fit into
  the room that machine code sees. A row of a page takes 0.70 of the cycles it took. This
  needs a runtime of `cig-native`'s interface 18.
- **`map` and `filter` are loops in machine code** (otmof-ops/cig-script#388; decision
  0044). The runtime made the calls of `xs.map(pack(x) => x + 1)`, some 29 cycles an item and
  450 for the call. Now the loop is made where the call is, with the function in it: 4 cycles
  an item, and ten items in 100 cycles where they took 737. It's done where the function is
  small and known: written in the call, or a name that has one function, as in
  `row.map(quote)`. It may have a loop or a `try`, call others and write to the list. Of ten
  everyday programs `table` takes 0.84 of the cycles and `template` 0.81. A walk is some 3 KB
  of machine code: the largest script has 138, and 5% more.
- **What one operation wants from memory it takes there itself, on x86-64**
  (otmof-ops/cig-script#388; decision 0045). `cmp r, [m]` stands for a read and a
  comparison, one more holder of a block is one instruction where it was three, and an item of
  a list is read by its index where the loop writes none. A cold block that wants the same word
  reads it again. A map's shape is compared where it lies. Fifteen programs take 0.97 of their
  cycles and 0.93 of their instructions, two tables that are multiplied 0.90 of the cycles, and
  a large program's machine code is 5% smaller. A build takes 2 to 5% fewer instructions, since
  the passes of the back end change a function in its own place.
- **A loop over a list begins in machine code though it writes to another list**
  (otmof-ops/cig-script#388; decision 0040, amended). It looks once whether that's the one it
  walks, and has the runtime copy it if so. Before, any write to any list, and any call that
  wasn't written in place, made it a copy: five holders more and five less for a walk of five
  objects. A script that finds its ways through a graph takes 0.86 of its cycles.
- **Where two ways meet, each brings what it knows of its own item**
  (otmof-ops/cig-script#388; decision 0041, amended). A heap looks for the smaller of two
  children, `if heap[child + 1].n < heap[child].n { child += 1 }`, and then read
  `heap[child].n` again, though either way had just read it. It stays known now, and
  `child + 1` is worked out once and not three times.
- **Literals with the same keys are one to a field** (otmof-ops/cig-script#388; decision
  0032, amended). Where a map may come from two places that write the same keys, a field in
  it asked its own place in the code for a shape and a distance. Both have one shape, so it
  lies where the literal says. A script with a heap of such records takes 0.91 of its cycles.
- **A loop over a range counts in one register** (otmof-ops/cig-script#388; decision 0043).
  Its index and its variable were two, each turn asked whether the index was the last int
  there is, and what a turn left was written behind the question whether there's another
  one. `for i in 0..n { s += xs[i] }` takes 17 instructions a turn where it took 22, and the
  small programs of `bench/compute` 0.98 of what they took.
- **A function with a loop, or with a `try`, goes in place of its call**
  (otmof-ops/cig-script#388; decision 0018, amended). One with a loop does if it calls nobody
  and has sixty instructions at most. One with a loop that calls itself has its short way in
  front of those calls, too. Of the ports of Are We Fast Yet, Permute takes 0.71 of the
  instructions it took, List 0.82 and Sieve 0.96. The machine code of all twelve is 1.04 as
  large. One with a `try` goes in as any other does. A loop that calls one takes 0.28 to 0.48
  of the cycles it took, and 0.72 where one call in fifty raises. Where each one does it's
  0.93 to 0.97: the loop is the bytecode's soon, as before. This needs a runtime of
  `cig-native`'s interface 18.
- **A small loop at the top of a script is machine code with what it calls**
  (otmof-ops/cig-script#388; decision 0010, amended). `for i in 0..20000 { advance(0.01) }`
  has no sample to speak of, so it took a second build. The first one has it now, and the
  second run of `nbody` takes 0.73 of the cycles it took.
- **What a run counted beside its samples says how hot a loop is**
  (otmof-ops/cig-script#388; decision 0010, amended). A loop that only calls what is hot has
  no sample, and neither has a sort key of one expression. The profile says how often such a
  call went into machine code, and how often a builtin called such a function. Both are
  weighed by that now, and are machine code from the next build on.
- **What a hot function calls is machine code with it** (otmof-ops/cig-script#388; decision
  0010, amended). A run asks for its machine code early, and by then no sample may have
  fallen in a short function that a hot loop calls. The profile's rule took that for a
  function nobody calls, and the VM made each call of it. Now the callers' samples count.
  The second run of Are We Fast Yet's Json takes 0.43 of the instructions, that of Havlak
  0.46 and that of CD 0.83. Building takes 1.07 of the time over the twelve ports (Havlak
  1.49, the most) and 1.01 over nine everyday scripts.
- **A number that may be an int or a float is taken for a float**
  (otmof-ops/cig-script#388; decision 0042). A table of quotients has both, so each sum and
  each product asked both of its numbers, and had two ways to go on. Now one question does,
  and two ints go on in a general version of the loop, once, until that ends. Two tables
  multiplied take 0.62 of the cycles they took, and a loop over ints what it took. What an
  object's own function gives is what that function says, also under a name that lists have
  a method under, like `sum` or `max`. A loop that makes objects, moves them and adds up what
  their `sum` says takes 0.53 of the cycles, as many as under any other name.
- **What was asked of a list's item is known until somebody may have changed it**
  (otmof-ops/cig-script#388; decision 0041). A swap of two items asked each index twice for
  its bounds, and `a[i][k]` in a loop over `k` read the row `a[i]` in every turn. Now a
  second look asks nothing, and what every turn reads is read in front of the loop. Two
  tables multiplied take 0.86 of the cycles they took, Permute 0.95.
- **`math.floor(a / b)` of two ints is one division** (otmof-ops/cig-script#388; decision
  0028, amended). It was a division to see whether there's a rest, another one of two
  floats, and the rounding of that, and `(i - 1) / 2` too, by which every heap finds its way
  up. Now the quotient is rounded where it's made, by a shift if the divisor is a power of
  two. So is `int(a / b)`. `math.floor(i / 2)` takes 0.8 cycles where it took 3.8, and a
  script that finds its ways through a graph with a heap 0.95 of its cycles.
- **What lies where nobody reads it is gone before a loop begins**
  (otmof-ops/cig-script#388; decision 0030, amended). A variable's place in the frame may
  have something from before the loop, and each turn asked again whether that owns memory,
  as did each way out. A turn that leaves nothing in such a place asks no more. Machine code
  of the ports of Are We Fast Yet is 0.96 as large, and that of 21 shorter programs 0.88. A
  function whose turns do leave something there is walked twice, so building cig-orchestrator
  takes a tenth more of the processor's time.
- **A loop over a list looks once for where its items lie** (otmof-ops/cig-script#388;
  decision 0040, amended), where nothing in it runs anybody else. It asked in each turn.
  Bounce takes 0.97 of the instructions it took.
- **`xs.pop()` is machine code's** (otmof-ops/cig-script#388; decision 0036, amended). It
  was a request of the runtime, with a frame made for it where the list was somebody's
  argument. Now the item goes from the list into the variable with the holder that it had
  there. A script that finds its ways through a graph with a heap takes 0.82 of the cycles.
- **A text that grows is made longer by machine code** (otmof-ops/cig-script#388;
  decision 0036, amended). `field += c` was one request of the runtime for each character.
  Where only the variable holds the text, up to fifteen bytes go behind it where it lies,
  as long as they go into the last part of its block. A script that reads a table character
  by character takes 0.7 of the cycles it took.
- **What is known to be a number isn't asked again when it's written over**
  (otmof-ops/cig-script#388; decision 0030, amended). `body.vx -= dx * mass` asked whether
  the old value is a float or an int, and then asked the same tag whether it owns memory.
  Nothing but a number has a difference, so it owns none. NBody takes 0.94 of the cycles it
  took.
- **One question about steps pays for whatever is sure to run behind it**
  (otmof-ops/cig-script#388; decision 0030, amended). A block took its own steps, and one
  begins wherever two ways come together. So the inner loop of Bounce asked seven times a
  turn. Now it asks once, and once more where a ball comes to a wall: 0.88 of the cycles.
  Ten ports of Are We Fast Yet take 0.967 of the instructions they took and 0.98 of the
  cycles, and machine code is 0.98 as large.
- **What a map has under a text is looked for once** (otmof-ops/cig-script#388; decision
  0028, amended). `if m.has(k) { m[k] += 1 }` looked for the key three times, and had a
  frame stand for each. Now the runtime says where the value lies, and machine code reads
  and writes it there, `m.get(k)` and `m.inc(k)` as well. A loop that does this for 100 keys
  takes 0.28 of the cycles it took, one with `m[k] += 1` 0.27 to 0.44, and one that only
  reads 0.50 to 0.76. An everyday script that reads records with errors in them takes 0.75,
  one that reads tokens 0.88.
- **A builtin that looks at nothing but its arguments needs no frame**
  (otmof-ops/cig-script#388; decision 0028, amended). `t.slice(0, 3)`, `m.has(k)`,
  `counts.inc(w)`, `str(x)`: machine code had the interpreter run each such call, and
  stood a frame up for it. Now it calls the builtin with the values as it has them. A text
  in quotes with up to three parts that aren't constants, `"${name}: ${n}"`, is put together
  the same way (decision 0027, amended).
  `t.contains("x")` takes 35 cycles where it took 64, and 37 where it took 136, in a function
  that machine code calls. Everyday scripts that count words and that read records with
  errors in them take 0.74 and 0.73 of the cycles, one that fills a page 0.82. The machine
  code of ten such scripts is 7% larger.
- **What a text comes before is machine code's to say beside one of the program's**
  (otmof-ops/cig-script#388; decision 0027, amended). `snuff c >= "0" and c <= "9"` was
  the interpreter's, 170 instructions for each half, where `if c >= "0"` was not. And
  beside a text of a single byte nobody is asked any more, whatever the other one says:
  its first byte settles it.
- **A `try` in a script's loop hides no more what its variables are**
  (otmof-ops/cig-script#388; decision 0030, amended). Behind a catch every register was
  expected to have whatever its place ever had. So a text that a script had read in
  front of a loop was none any more behind the first `try` in it, nor in any function
  that it was given to, and `text[i]` went to the runtime there. Now it's expected to be
  what it was where the `try` began, or what that wrote. With both changes a script that
  takes a small language apart by its characters takes 0.31 of the cycles it took.
- **A loop over a list begins with a `mov`** (otmof-ops/cig-script#388; decision 0040).
  CigScript walks a list itself, and no copy of it, where nothing in the loop writes to
  one (its decision 0039). Machine code still had a frame stood up for the interpreter
  to begin each such loop: 580 instructions. Now it takes the list by itself. And what
  the runtime has to begin, a loop over a text, a map or a list that is written to, it
  begins without a frame. A loop over rows of three numbers takes 0.44 of the cycles it
  took, `nbody`, which walks five bodies at a time, 0.85, and `csv` 0.96.
- **The fields of an object lie in its block** (otmof-ops/cig-script#388; decision 0039).
  A list or a map of up to 32 values is one block in cig now, where it was two. The word
  that says a map's shape says by a bit whether its values lie there, and machine code
  holds that word to a shape it knows anyway. So it goes on to the field and asks nothing
  more, and a loop that goes from one object to the next waits for one load at each where it
  waited for two. Seven of the ports of Are We Fast Yet take 0.85 of the cycles they took,
  Storage 0.78, Json 0.82 and List 0.84.
- **A map's function may be called `contains`** (otmof-ops/cig-script#388; decision 0028,
  amended). Machine code calls a function that lies in a map by itself, but didn't under a
  name that texts or lists have a method of: `o.cls.contains(o, x)` was left to the
  interpreter, with a frame stood up in vain before. The number of arguments says that this
  is no list's method. Where it doesn't, as for `o.get(k)`, the program says whether a map
  with such a function comes there. Havlak of Are We Fast Yet makes 665,170 such calls, and
  takes 0.81 of the cycles it took.
- **A straight way asks for its steps once** (otmof-ops/cig-script#388; decision 0030,
  amended). Machine code takes the steps of a block where the block begins, and a
  block ended at every read of an item and at every call in place. Now it goes on until
  something jumps there. Queens takes 0.93 of the instructions it took, Towers 0.94, and
  machine code is 0.974 as large.
- **What a call is given is lent** (otmof-ops/cig-script#388; decision 0038). A caller
  wrote each argument into the frame of the function it called and counted a holder for
  it, and the function loaded it there again and let go of it. The first four come in
  registers of the machine's now. The caller holds them for as long as the call takes,
  and the function counts one only where it keeps it. Nine programs of Are We Fast Yet
  take 0.925 of the cycles they took in the mean (List 0.80, Permute 0.87, CD 0.89),
  and machine code is 1.15 times as large.
- **A loop takes a number in two kinds** (#388, decision 0038). `half = n / 2` with an odd
  `n` in front of a loop left the machine code for the whole loop.
- **A loop with a `try` costs exactly what it costs without one** (otmof-ops/cig-script#388;
  decisions 0008 and 0030, amended). Four hundred million turns over a list take 12.8
  billion instructions either way. With a `try` they took 112 billion: the interpreter
  opened each one and closed it, so most of such a loop was left to it. CigScript finds the
  `try` that takes an error by where that was raised now, and machine code has nobody to
  ask. The catch, where nothing is known, goes on by itself up to the next turn, and the way
  that runs forgets nothing for it. Only what the catch reads costs something: each write of
  it in the `try` is a store. A script that turns texts into numbers takes 0.80 of the cycles
  it took, and one that checks records 0.58. A loop in a catch has machine code as any other
  does. An error that's caught ends the machine code it's raised in, which is entered again
  at the catch. So a loop that raises in each turn is the bytecode's after 64 errors, and
  takes 1.05 to 1.06 of the cycles it took. A `try` with a burn inside is opened by the
  interpreter as before.
- **Machine code calls a function that has a `try`** (otmof-ops/cig-script#388; decision
  0038, amended). The interpreter made such calls, so a loop that calls one hardly ever got
  machine code. Such a loop takes 0.09 to 0.22 of the cycles it took, and 0.11 with an error
  in one call of fifty. With one in every second call it takes 0.90, and with one in every
  call 1.05 to 1.15: then the function's machine code is given up, and the loop's asks the
  runtime for each call.
- **A function that writes a variable of the script's is written where it's called**
  (otmof-ops/cig-script#388; decision 0018, amended). It has captured something, so it's
  called through a value, and only a profile said which function that is. Where there's
  none, the program does now. A loop that calls one takes 0.37 to 0.50 of the cycles it
  took, and CD of Are We Fast Yet 0.88. Nobody has counted how often such a call comes, so
  only functions of 20 instructions at most go in place by this, or 40 where a loop calls
  them. Most scripts take 1.0 to 1.4 times the work to compile for it, Havlak among them.
- **A function puts texts and lists into the script's variables by itself**
  (otmof-ops/cig-script#388; decision 0030, amended). `last = line`, where `last` is a
  variable around the function, had the runtime write it each time, unless it was a number.
  Now only a variable's first list, map or function is the runtime's to write. A loop that
  calls a function which does this takes 12 cycles a turn, where it took 152.
- **A `finally` is no reason to leave a function to the interpreter**
  (otmof-ops/cig-script#388; decisions 0008 and 0030, amended). CigScript writes the block
  out once for each way out of its `try`, so what comes next is known on each. A loop with a
  `finally` in each turn takes 0.022 of the cycles it took, and exactly the instructions of
  the loop without one. A call of a function that counts a variable up, and down again in a
  `finally`, takes 0.054: 24 cycles for 441. With an error in one turn of fifty it's 0.095,
  and with one in every turn 1.09, since the loop is the bytecode's again then. An everyday
  script that reads records with errors in them takes 0.62.
  One that is long, or that has a function in it, is the interpreter's as before.
- **A function that shares a variable with one inside it is made as any other**
  (otmof-ops/cig-script#388; decision 0030, amended). A script with one function that
  reads a variable of the script's was made one instruction at a time, and called
  nothing by itself. Now the variable is read and written where it lies, too: a loop
  that adds to one takes 0.06 of the cycles it took. In front of the same 25 programs
  such a variable cost 1.16 times the cycles, in one of them 3.3 times. It costs nothing
  that can be measured now. This needs a runtime of `cig-native`'s interface 17.
- **A function with a `try` is made as any other** (otmof-ops/cig-script#388; decision
  0030, amended). It was made one instruction at a time, with every register in the VM's
  frame, and so was a script's own code if it had a `try` anywhere. Now only what the
  catch reads is in the frame, and only inside the `try`, where an error may come from
  each instruction. An empty `try` in front of 25 small programs cost 1.16 times the
  cycles, in one of them 4.5 times. It costs nothing that can be measured now. And a
  function that has one gets the small functions it calls written in place.
- **The plan knows what it costs to make a list** (otmof-ops/cig-script#388). It had
  each at the price of a call of the runtime, so a loop that does little else than make
  lists or maps stayed bytecode, for which machine code takes 0.52 to 0.64 of the
  cycles. And what only an error leads to is weighed by itself: the VM comes to a
  handler, so machine code there may have to pay for a way in and a way out. A test holds
  133 loops that do one thing each, 277 programs for as many kinds of values, to staying
  in machine code.
- **A function leaves nothing behind** (otmof-ops/cig-script#388; decision 0037).
  One that returned left in its registers what they had, and each call began with a
  look at all of its own for that. Who returns lets go of it now, and mostly knows
  what it is without asking. Seven programs of Are We Fast Yet take 0.96 of the
  cycles they took (Permute 0.91, Towers and Queens 0.94), and their machine code is
  0.83 of its size.
- **A character of a text, and a list of so many places, need no call of the
  interpreter's** (otmof-ops/cig-script#388; decisions 0027 and 0036, amended).
  Machine code finds `s[i]` by itself where each character of the text is a byte, and
  `[null].repeat(n)` makes one list where it made two. Of the twelve programs of Are We
  Fast Yet, Storage takes 0.64 of the cycles it took and Sieve 0.73.
- **A map's own `len` may change what machine code knows** (otmof-ops/cig-script#388;
  decision 0028, amended). A map can have a function of its own under the name of any
  method. For `o.len()` machine code went on behind the call with the lists, maps and fields
  it had read in front of it, though that function may have put others there: such a
  program could crash. No release has the code that did it. Found by reading.
- **How many keys a map has is a load** (otmof-ops/cig-script#388; decision 0028,
  amended). Machine code had `len` for lists and texts and asked the interpreter for a
  map's, with a frame stood up for it. Each check that a value is a record asks for it, so
  CigarScript paid most: CD of Are We Fast Yet takes 0.61 of the cycles it took there.
- **Comparing two lists, two maps or two texts keeps a loop in machine code**
  (otmof-ops/cig-script#388; decision 0027, amended). Such a comparison counted as a
  guess that failed, and after 64 of them the loop went on as bytecode to its end.
  The interpreter is asked with the two values alone now. A loop that compares two
  lists takes 0.43 of the instructions it took, and one that puts two texts in order
  0.28.
- **A script's own loops know what stands in front of them** (otmof-ops/cig-script#388;
  decision 0027, amended). Of a script's own code, and of a function that runs once, only
  the loops are machine code. A loop found the texts and the numbers it works with in the
  VM's frame, and knew no more of them than their kind. Now it knows which constants the
  bytecode has loaded there: a loop at the top level of a script that puts the characters
  of a text in order takes 0.08 of the cycles it took.
- **A loop knows the texts it compares with** (otmof-ops/cig-script#388; decision 0027,
  amended). `c == " "` in a loop compared two texts that machine code knew nothing
  of, since the bytecode loads the space in front of the loop. It has the bytes in the
  code now. And a character that was read by its place is compared by its byte, in
  order too: `c >= "0" and c <= "9"` is two comparisons of numbers. With this and the
  two changes above, a loop that counts the words of a text by its characters takes
  0.06 of the cycles it took, and the twelve programs of Are We Fast Yet take 0.88:
  Json 0.57 and Havlak 0.92.
- **Machine code fills lists and maps by itself** (otmof-ops/cig-script#388; decision
  0036). `{x: a, y: b}` and `[a, b]` were the runtime's to make: machine code wrote the
  values to the VM's frame, and the runtime read them back out of it. Now it asks for an
  empty block, puts the values there itself, and knows them from then on, so `o.x`
  behind a literal reads nothing. A value that nobody reads again moves instead of being
  counted twice, and what a program lets go of no longer needs the VM's frame. With the
  next change, the twelve programs of Are We Fast Yet take 0.82 of the cycles they took,
  binary trees 0.41, and twenty small programs that only make things 0.64.
- **A map is asked once what it is** (otmof-ops/cig-script#388; decisions 0032 and
  0033). Each place that reads a field kept the last shape it had met, and asked for the
  shape and for the field's distance each time. The analysis knows lists and maps by the
  place that makes them now, so a function reads a literal's shape where it's entered,
  asks each map for it once, and has every field at a distance it knows. And nobody asks
  any more whether a list or a map is borrowed: none is while machine code runs. The
  machine code of seven of those programs is 0.58 of what it was.
- **A variable outside a loop stays in its register** (otmof-ops/cig-script#388;
  decision 0035), on x86-64. It was written to its word in the frame each time,
  and five registers stood idle there. Now it goes there where somebody needs the
  register, and the five are borrowed from the caller where the others run out. The
  twelve programs of Are We Fast Yet take 0.96 of the cycles they took (Towers 0.86,
  Permute 0.93, Queens 0.94, List 0.94).
- **Cold code is called less** (otmof-ops/cig-script#388; decision 0011, amended),
  on x86-64. Equal runs of code that seldom runs are there once, and called. In a
  program made of objects that code isn't seldom, and a processor goes on from one
  jump a cycle. A run of less than 16 bytes stays where it is now, and a way that
  ends in an error is out of the way of the other. The twelve programs of Are We
  Fast Yet take 0.96 of the cycles they took, List 0.83 and CD 0.89, and their code
  is 6% longer. Of 84 programs one takes 0.8% more, and none more than that.
- **Functions are made side by side** (otmof-ops/cig-script#388; decision 0034).
  The largest script here, of 612 kB, builds in 1.0 seconds on six processors, where
  it took 2.8. A small one takes what it took, and the bytes are the same however
  many threads there were.
- **A value could get lost where ways meet.** Where two values that one variable
  held share a register on one way and not on another, and registers waited for
  each other in two circles, a third one's word was written over. Random functions
  of a new kind show it, one in 100,000, on x86-64. No program did.
- **Larger functions are written where they are called**
  (otmof-ops/cig-script#388; decision 0031). A function of up to 80 instructions
  of bytecode is, and up to 600 in all in one function: it was 40 and 200. Towers
  takes 0.69 of the cycles it took, Bounce 0.64, and the ray tracer 0.83. The
  machine code grows by 15 to 18% in programs that have such functions.
- **An object that is filled field by field keeps its code going**
  (otmof-ops/cig-script#388; cig-script's decisions 0032 and 0033). A field that a
  map hasn't got yet was the interpreter's to add, so machine code stopped there
  and was entered again behind it. The pinned cig adds it at once, where it learned
  what the map becomes, and the code goes on. Map literals and JSON text take fewer
  steps too. Twenty small programs that only make things take 0.81 of the cycles
  they took, and the seventeen systems programs 0.97.
- **Machine code is made from a picture of the frame**
  (otmof-ops/cig-script#388; decision 0030). It was made one bytecode instruction
  at a time, and each asked again what the one before had found out: which kind a
  value is, who holds it, where a list's items lie, which shape an object has. In
  programs made of objects half of the machine instructions were such questions.
  Now a function is walked once with a picture of what is known in hand, and each
  thing is asked once. A value goes to the VM's frame, and is counted, only where
  somebody else looks. Where a value isn't what was expected, the code goes on in a
  second version of the block, which takes whatever comes. The twelve programs of
  Are We Fast Yet take 0.71 of the cycles they took, and the seventeen systems
  programs 0.87.
- **Machine code calls a function that lies in a map**
  (otmof-ops/cig-script#388; decision 0028). `o.f(x)`, the way a script writes
  an object, was the runtime's to call. Now the body finds the function and
  enters it. `len`, `float`, `int` and eight functions of `math` are a few
  instructions instead of a call too, and what they give has a type. With the
  next change, the twelve programs of Are We Fast Yet take 0.86 of the cycles
  they took, and the seventeen systems programs 0.82.
- **A build knows whom a call through a value reaches**
  (otmof-ops/cig-script#388; decision 0029). It follows each function through
  variables, captures, arguments, results and maps to the calls that may find it,
  and goes by that when it settles which functions are worth machine code. That
  was a guess by the number of arguments, and most programs with closures,
  objects or functions that call each other lost by it. The largest script here
  has 6.6 MB of machine code now, and starts as fast as before.
- **A call through a value lets go of the function when it returns.** Machine
  code left it in a register until some later call took that, so a closure and
  what it captured could live longer than on the bytecode.
- **Machine code calls machine code, and a module has one plan**
  (otmof-ops/cig-script#388; decision 0026). A function's machine code couldn't
  call another's, so it paid in loops and hardly anywhere else. Now it enters
  the other one directly: by index, through a value, and with the numbers alone
  where a function takes only numbers. Which functions are worth machine code is
  settled for the whole module, since that rests on who calls them. Over twelve
  programs of Are We Fast Yet a default build takes 0.45 of the cycles it
  took, with the three changes below. Programs made of small functions gain
  most: `permute` takes 0.16, `towers` 0.21, `bounce` 0.30.
- **Texts are compared and loaded by machine code** (otmof-ops/cig-script#388;
  decision 0027). `x == "true"` asked the runtime, for 490 instructions. The
  text's length and bytes are numbers in the code now, and it takes 34. A
  program that parses JSON takes 0.52 of the cycles it took.
- **A float on one side makes a float.** `x / size - 1.5` was a number of a kind
  nobody knew where `size` comes from a caller, and so was all that a program
  worked out from it. Whatever is on the other side of a float, arithmetic gives
  a float or an error, and the compiler goes by that now. `mandelbrot` takes
  0.17 of the cycles it took.
- **A value is asked what it is before it's read.** `if f(x)` read the answer as
  an int and as a bool, and chose. A bool that was just written can't be read
  that wide until it's in the processor's cache: some 13 cycles each time.
- **A build has more machine code.** The largest script here, 948 KB with 1,037
  functions, has 3.3 MB of it where it had 0.6. It starts as fast as before.
- **Machine code looks into lists and maps by itself, and counts who holds
  them** (otmof-ops/cig-script#388; decision 0025). It asked the runtime where a
  list's items lie, which shape a map has, to share a value and to let go of one:
  40 to 100 instructions each time, for something that takes three to seven
  where it lies. A program that walks records takes 0.58 of the cycles it took,
  built as it is by default.
- **A compiled CigarScript program runs like its untyped twin**
  (otmof-ops/cigar-script#77 and #78, by the new pin). A check that is proven is
  left out in generic code too, and one that stays reads the fields. The twelve
  programs of Are We Fast Yet executed 3.2 times the instructions of the same
  programs in CigScript, and execute 0.92 of them now.
- **A native run that loses a value fails the suite.** In a build that counts
  them, each program of the differential suite has to leave as many lists, maps
  and scopes behind as its bytecode does. A value counted once too often prints
  nothing wrong, and is never freed.
- **A compiled program can time itself:** `time.mono_ns()`
  (otmof-ops/cig-script#409) counts nanoseconds on a clock that only goes
  forward. The pins move to the cig and the CigarScript that have it. That
  CigarScript also builds a program from more than one `.cigar` file
  (otmof-ops/cigar-script#73).
- **The Linux releases for ARM are loaded at another address each time**
  (otmof-ops/cig-script#339; cig's decision 0026). `cigcompile` and
  `cig-cherry` for 64-bit and 32-bit ARM Linux lay at a fixed address, where
  every other release is position-independent: Rust links a static program
  that way for x86-64 only. `ci/static-pie.sh` links theirs, and a release
  reads each Linux build's own bytes for it.
- **The budget for a compiled hello's memory is on what it has of its own**
  (otmof-ops/cig-compile#30): under 2 MB, and it has 0.5. It was on the peak, 14 MB, and
  most of that is the program's file, which the kernel maps in pieces as large as it likes.
- **The speed gate times what ships**: the static runtime, with the allocator a
  release has, and each round from files written anew. It timed a build nobody
  has, which was 11% slower on `maps` for a reason no release had
  (otmof-ops/cig-script#406).
- **cig's own back end has a name: cig Flint** (otmof-ops/cig-script#339, step
  4d). It's asked for by it, `--backend flint` or `CIG_BACKEND=flint`, and
  `cigcompile targets`, a program's record, `cig-cherry --versions` and the
  tin's entries say it. `own`, its name for some days on `main` and in no
  release, is refused with the new one and what to type. A script's kept
  machine code is made again once, as after any change of its maker.
- **The differential suite runs scripts warmed on macOS and on Windows**
  (otmof-ops/cig-script#349). `DIFF_WARMED` was Linux's, because cig kept a
  script's native code there alone. It now runs wherever a stage `c` program
  loads native code: Linux and macOS on x86-64 and aarch64, Windows on x86-64.
  - CI runs every script warmed on all three systems, on Windows the generated
    programs made for native code as well, with code that comes in the middle
    of a run (`DIFF_LATE`); the workflow says which rows are left out on which
    system, and why. A leg that is to run warmed rows fails where none ran,
    and the suite fails wherever scripts were warmed and none loaded its code.
  - Scripts are left to warm themselves where the pinned cig starts a
    compiler by itself, which the suite asks of cig; its log says where it
    starts none.
  - Tests and CI: nothing a build or a program does is changed.
- **`cig-cherry` is released for macOS and for Windows** (otmof-ops/cig-script#349):
  `cig-cherry-<version>-macos-aarch64`, `-macos-x86_64` and
  `-windows-x86_64.exe`, each with its `.sha256` and its attestation, beside
  the two for Linux. `cig cherry warm` on those systems, and a run that warms
  its script by itself, start that file.
- **On aarch64 the machine code is made by cig's own back end** (#144, its O7;
  decision 0024), as on x86-64: on Linux and on Apple silicon. Of 76 built
  programs 49 are faster than with Cranelift on a Neoverse N2 and none is
  slower, 41 are faster on a Neoverse V3, and the mean is 0.95 and 0.96 of the
  time; programs with declared types take 0.93 and 0.92. Compiling takes
  0.65 and 0.63. `--backend cranelift` is still there.
- **A variable that lives for a few instructions has a register** (decision
  0011, section 4). A loop gave each register to one variable for all of its
  turn, so values made and used at once went through the stack: 81 words a turn
  in `nbody`, 9 now. Variables that are never wanted at the same place share a
  register, and one that no call finds alive may have a register calls use. On
  a Neoverse V3 `nbody` went from 1.21 of Cranelift's time to 0.92. On x86-64
  it executes 2.8% fewer instructions, the typed one 4.9%.
  - Where the back end finds two such variables wanted together after all, it
    refuses the function before any code of it runs, and makes it once more
    with a register for each variable alone. `cig-cherry --report` says so in
    the function's line (`made the second way, ...`): that is a defect to
    report, and the code is right.
- **A short run of cold code in a loop is not called any more** (#144; decision
  0011, section 5), on x86-64. Cold code is laid small: a run of steps that is
  there often is there once, and called. But what the generator calls cold is
  not always seldom. A list of records takes the way aside for every element,
  and a turn of `bench/typed/records.cigar` made five calls and five returns
  for a few instructions each: up to 1.19 of Cranelift's time. In a loop a run
  is called now only where it has 24 bytes or more. The scripts' code is 3%
  longer for it, 0.64 of Cranelift's size.
- **Stage `c` programs on Windows and macOS** (otmof-ops/cig-script#349;
  #144, O6; decision 0023). A build makes machine code for Windows on
  x86-64 and for both Macs, where it made a stage `b` program: a hot loop
  runs there as it does on Linux. The machine code is the same bytes on
  every system of a processor. `--stage c` for those targets is no longer
  refused, a build with no `--stage` makes it wherever the runtime runs it
  (cig's next release will; 1.26.0's does on Linux), and `cigcompile
  targets` says so. Windows on ARM, `universal2-apple-darwin`, 32-bit ARM
  and FreeBSD stay at stage `b`.
  - A function with a frame of exactly a page touches it before it is
    taken, as larger ones did: on Windows a page of the stack that is
    stepped over is a fault.
  - The suite asks every stage `c` program whether it loaded its machine
    code, and fails where most didn't. A runtime that loads none runs the
    bytecode and says the same things, so comparing alone couldn't tell.
- **A typed function's straight code has its calls written in place** (#171;
  decision 0022, section 4). With no run seen, a call outside a loop was always
  a carried call, so a function such as a ray tracer's `hit` (three calls of
  small functions on records and no loop) got no machine code at all. Where a
  `.cigar` file's declared types give the function a record, the plan now
  weighs those calls as the callee's instructions, as it does with a run's
  profile. A function no declared type reaches, and every `.cig` script, is
  planned as before.
  - The systems set's ray-tracer runs in 0.66 of the instructions and 0.78 of
    the cycles; its machine code grows from 16 KB to 106 KB. Of 46 other
    programs measured one changes (1,824 bytes, the same speed).
  - The plan's cost figures were measured again on this generator
    (`docs/research/data/plan-costs`, "Measured on 2026-12-26"). None is
    changed: the one that is far off, `view`, cannot move alone.
- **A `.cigar` file's declared types reach the back end, as guesses that are
  checked** (otmof-ops/cig-script#339, steps C2 and C3; #34, S5; decision
  0022). A program a build makes has no runs behind it, so its machine code
  asked at each use what a list's element or a record's field is. A `.cigar`
  file says those types. Each is compiled the way a profile's guess is: the code
  compares the value's type where the value is made, holds it in a machine
  register on that type, and goes on in the bytecode at that instruction when
  it is another. Nothing relies on a declared type: mild code that puts a text
  into a `List<Int>` through an untyped function, and a checker that is wrong,
  cost a compare and change no result.
  - **What it gives.** Over twenty-two programs (the six of `bench/typed/` and
    the sixteen of cigar-script's systems set) a program with its types takes
    0.947 of the cycles and 0.929 of the instructions of the same build without
    them, and prints the same: `nbody` 0.71, `spectral` 0.78, `fannkuch-redux`
    0.84. None executes more instructions for its types. Two are over 1% in
    cycles, `binary-trees` (1.013, which is what the place of its stack does to
    it) and `regex-redux` (1.012, open). The decision has the table: each
    program as a `.cig`, as a `.cigar`, as a `.cigar` whose types do not reach
    the back end, and the checks left in it.
  - **A check that is left at run time is a compare of a tag.** cigar leaves
    out every check its checker has proven and writes the rest out
    (`type_of(n) == "int"`, with `or` for a float and for a value that may be
    null). Machine code reads the value's tag for it, makes no call of
    `type_of` where nothing else reads its text, and has a constant where the
    value's type is known; `!=`, a check as a value and a check in a loop are
    covered, and so is any script's own test of a type written that way. A
    small function with a check in front is still written where a loop calls
    it (decision 0017). A script's own `type_of` is called as it was, steps are
    counted as they were, and a program's bytecode is unchanged.
  - **A declared type stays a guess for good.** Leaving out every compare of a
    declared type's guess was built to be measured and not kept: it would save
    0.35% of the cycles and 0.76% of the instructions over the same programs.
  - **A build says what it guessed.** `cigcompile build --json` has
    `native.guessed`, how many functions have a guess from a declared type, and
    the program's record says `guessed`. Such a program carries the guesses in
    a section of its own, `guesses`, not required and never read by a runtime,
    and `cigcompile verify` compiles it again from that. `CIGCOMPILE_DECLARED=0`
    builds without them, for the compiler's own tests and measurements.
  - **Held by** `tests/cigar_corpus.rs`: every program of a cigar-script
    checkout with the guesses in its code, each one with a guess built a second
    time from types that all lie, and six by-hand programs whose types lie at
    run time, all held to `cigar run` with both back ends (1,560 rows of 355
    programs with the pinned cigar-script, none differs). A file that only the
    tree-walker runs is built as the stage a program it can be and held the
    same; such files are counted, and one more than there are fails the test.
    The differential suite has two scripts of checks, cig's `type_of` and a
    script's own (`tests/corpus/through/type-names*.cig`).
  - **The gates for `.cigar` programs** are in the decision, beside CigScript's
    (decision 0016, and 0011 for aarch64). `ci/back-ends.py` takes `.cigar` files as a set
    of their own: the six of `bench/typed/` and, from a cigar-script checkout
    (`--cigar-src`, or `CIGARSCRIPT_SRC`), the sixteen of its systems set, each
    with its argument and its input made, at a size that takes 20 to 200 ms.
    It times the generator on the text each file lowers to, says what part of
    a whole build that is, and names every program it left out with the
    reason. `back-end-gate.yml` clones the pinned cigar-script for it.
- **Straight code keeps its variables in registers** (#144, its O5; decision
  0011). Only loops did. A long chain of sums takes 0.79 to 0.93 of the cycles on
  an Intel processor and as little as 0.59 of Cranelift's time on an AMD one.
- **The nightly's random programs fit their limit on Linux again:** 540 of each
  kind a night on each of its two machines, in six jobs, where it was a
  thousand in four. Since they're built by two back ends and from four kinds
  of profile, each of the four had taken over 80 minutes and was stopped, with
  nothing found.
- **`back-end-gate.yml` measures a back end where its default is decided**: how
  fast its code is and how long it takes to make, on an x86-64 and an ARM runner,
  and hours of random functions on both.
- **cig's own back end makes aarch64's code too** (#144, its O4).
  - It has its own encoder, held to what GNU `as` makes of 8,028 instructions,
    and the pass, the loops' registers and the checks of x86-64's.
  - Random functions of the IR are held to the interpreter of the IR as on
    x86-64: what they return, what they leave in memory, every call they make.
  - The differential suite compiles every row on aarch64 with both back ends, as
    it does on x86-64.
- **A function that makes functions is written where a loop calls it**
  (otmof-ops/cig-script#339, step 4c; decision 0018, section 7). `counter(i)`
  that gives back `pack() => n + 1` was a call in every turn. What the new
  function captures are registers of its maker, so the runtime can make it with
  no frame, and both the maker and what it made are in the loop's machine code.
  `closures` takes 0.535 of the cycles it took. A maker that hands on what it
  captured itself stays a call.
- **`cig-cherry --try <I>` puts one function's body into the answer whatever
  pays** (otmof-ops/cig-script#339; decision 0021). The rule of volume is a
  model, and a function it refuses may be faster compiled all the same. cig
  names one, has it built, and times it against its bytecode inside a run.
  - The body is the plan's where the plan has one, with a way in at each loop,
    and the one `--rule every` gives otherwise. It gets no typed entry, and
    every other byte of the answer is what it is without `--try`.
  - A function whose record in the profile says that a trial found it faster
    is compiled whatever the rule of volume says, typed entries included.
  - `--versions` has the line `try 1`, and `--report` a line for the function.
    Profiles are format 4.
- **A `.cigar` file's program is held to `cigar run`** (otmof-ops/cig-script#339,
  step C1). `cigar run` is the reference for a `.cigar` file as `cig run` is for
  a script, and there is one way into the back end: the file is lowered to what
  a `.cig` script is and goes on from there.
  - **`tests/cigar_corpus.rs`** runs every program of a cigar-script checkout
    (`CIGARSCRIPT_SRC`: its `tests/corpus/run`, `tests/corpus/runtime`,
    `tests/fixtures` and `bench/fixtures`, and the files of `tests/corpus/check`
    that its check refuses) and four burn programs of its own under `cigar run`
    and as the program `cigcompile build --stage c` makes, with `--backend flint`
    and `--backend cranelift`, each as a build makes it and with a body for every
    function. 220 programs in 880 ways, and 0 differ. It holds standard output, standard error, the
    exit code and the files left, and for a burn the journal and what `cig
    unburn` puts back; at the strength the file declares, and a mild file also
    at medium and at full. A file `cigar run` refuses must be refused by the
    build in the same words. It counts what it compared and has floors on the
    counts; without `CIGARSCRIPT_SRC` it says that it compared nothing.
  - **`cigarscript` is cigar-script as it is today**, where it was a commit built
    on cig 1.20.0, and cigar-script pins the cig this workspace pins: a build
    holds one cig where it held two (`fuzz/Cargo.lock` too). `11-names-of-your-own.cig`
    builds as a mild `.cigar` file with it.
  - **A build says what cigar's check warns of before the notice about `strength
    full`**, the order `cigar run` says the two in, and finds the warnings again
    on every build, where a build that changed nothing said the ones kept with
    the program. Test: `a_full_files_warnings_come_before_its_notice_and_once_a_build`.
  - **A run-time error is shown where the file was written** (cig-script's
    decision 0021). A program of a medium or full file carries the file as
    written and the lowering's map of it in one more section, `written`, after
    its bytecode and its native code, and cig's runtime shows a run-time
    error's line, column, text and caret from them, as `cigar run` shows them.
    The section is not required: a runtime that does not know it runs the
    program and shows its places in the lowered text. `cigcompile verify`
    holds the section's version and reads its body. The suite compares
    standard error as each side wrote it, with nothing read through a map in
    between, and holds the rows whose program showed such a place to a floor.
- **A small function is written where a loop calls it** (otmof-ops/cig-script#279,
  its S5; decision 0017). A loop with a call in it had to leave its machine code
  for the call, so it mostly had none. Now machine code does what the function
  does in the call's place, for functions of up to 40 instructions that work on
  numbers, bools and null and have no loop. `spectral`, warmed, takes a tenth of
  the cycles, and a loop in `main()` that calls a function of one line takes 3.4
  ns a turn where it took 27.
  - What such a call gives has a type, so what a loop adds up through a function
    stays in its register.
  - Where the function cannot go on (an overflow, a zero divisor, a step budget
    that ends in it), the runtime makes the whole call from its first
    instruction, so errors and steps are what they were.
  - `cig-cherry --report` says how many calls a function's body has in place.
- **So is one that works on lists, maps and texts** (decision 0018; it needs
  otmof-ops/cig-script#387, which this pins). The function and what it calls are
  compiled as one: what the loop knows of a list or a map holds inside the
  function too, and an argument that is only read is not copied.
  - A bubble sort whose loop reads by `at(xs, j)` takes 0.04 of the cycles it
    took, records that a function moves 0.19, and sums of vectors 0.35. A loop
    that calls nothing takes what it took.
  - It also holds in a program that is built without a profile, for the calls in
    loops: `spectral` built that way takes 0.17 of the cycles.
  - Where machine code cannot go on inside the function, the bytecode goes on
    there, in the function, at that instruction. Errors, steps and traces are
    what they were.
- **So is one that is called through a value** (decision 0019; it needs
  otmof-ops/cig-script#389, which this pins): a function that a function was
  given, one from a table, a closure. A profile says which functions a run saw
  there. The call is written for each of them, up to four, behind a question
  whether the value is that one, and any other is called as it always was.
  - Warmed, a `map` written in the script takes 0.08 of the cycles, a sort that
    is given its comparison 0.22, `dispatch` 0.42.
  - What a closure captured is read and written where it lies. Two closures on
    one variable, or a closure and the function that calls it, see each other's
    writes.
  - The suite counts what a run leaves behind, in a build that does
    (`--features count-values`): native code that loses a list prints what it
    should, and only the count says so. A leg of CI runs it.
- **What a loop asks the runtime for costs less** (decision 0020; it needs
  otmof-ops/cig-script#390, which this pins).
  - **`xs.push(v)`** is one question where it was three or four: the list is
    added to where the script has it, and the value taken from where that is.
  - **A field of maps of several shapes** is found where its instruction found it
    before, for every shape it met and not for the last one alone.
  - A loop over records of two to four shapes takes a fifth of the cycles, the
    game's loop 0.70, one of pushes 0.75 and `strings` 0.86.
- **A name for a constant is the constant** (cig-script's decision 0022, in what
  this pins). A function that reads `stick MOD = 1000003` from the top of a script
  has the number there, captures nothing for it, and can be compiled and called
  as one that names nothing. A loop that calls a function with two such names
  takes 0.21 of the cycles once it is warmed.
- **A value that is copied counts as read by whoever reads the copy**, when a
  profile's records say which type to hold it as.
- **The differential suite leaves programs nobody wrote to choose for
  themselves** (`DIFF_ALONE=<seed>:<count>`). Each call of a generated program is
  made some thousand times, until its runs are worth compiling, and then nothing
  is asked of it but `cig run`: whatever cig picks, run after run, prints what the
  tree-walker prints. Every night has new ones, on x86-64 and on aarch64.
- **Every night's random programs run on aarch64 Linux too,** and so does native
  code that comes at each of a script's first 300 steps.
- **The differential suite takes native code away again**
  (otmof-ops/cig-script#386, which this pins): beside code that comes at any
  step, a body is left after any number of steps and gone back to, and a run's
  functions are tried in turns of any length, and given up.
- **x86-64's machine code is made by a back end of cig's own** (#144; decisions
  0011 and 0016), for every build and every warmed script. It has passed the
  four gates the issue sets. Cranelift stays beside it: for aarch64, as what
  you can go back to (`--backend cranelift`), and as what it is held to in CI
  and every night.
  - **You choose with `--backend auto|cranelift|own`**, on `cigcompile build`
    and on `cig cherry warm`, or with `CIG_BACKEND` for one run. `auto` is the
    default. The program's record names what made its machine code, `cigcompile
    verify` compiles again with it, `cigcompile targets` lists what each
    target has, and `cig-cherry --versions` has a line for each.
  - Over 43 programs its code takes 6.6% fewer cycles than Cranelift's and
    10.4% fewer instructions, in 0.57 of the bytes, and in 0.43 with a body
    for every function. Compiling takes 0.58 and 0.44 of the cycles,
    everything counted. `cig bench` finds 38 of 75 built programs faster and
    none slower.
  - It is one pass over the IR, with an encoder of its own. A loop's most used
    variables have a register for the whole loop, a value has one for as long
    as what the registers hold is known, and the block for an answer that
    hardly ever comes costs the way that runs nothing.
  - Four passes from IR to IR go before it. A question that has parts is asked
    part by part. What is known is not worked out again. What only one way
    needs is made on that way. A variable that counts is written before the
    question whether it may, and put back on the way aside: counting a step
    takes two machine instructions where it took five.
  - A last pass lays the code down tight. Most of a function is ways aside that
    hardly ever run, and much of that was the same code once for each way.
    Ways that end alike have one end, a run that is there often is there once,
    and every jump is as short as its way.
  - It does what the interpreter does over the whole differential suite, with
    a body for every function, from profiles that tell the truth and from ones
    that lie, and warmed. No random function shows a difference either, in 24
    CPU hours of them, which step aside into cold blocks and come back as
    cig's own code does.
  - A frame larger than a page is touched page by page, and a test says so of
    both back ends.
- **A script that is running gets a way into every loop it is in**
  (`cig-cherry --running`, otmof-ops/cig-script#256). A function whose calls
  all go to a typed entry had no body, so a run that asked for its machine code
  in the middle of such a function's loop could not get into it. The run says
  which functions it has a frame of, and each gets a body with a way in at the
  head of every loop. The first run of a loop of 60 million turns takes 213 ms,
  where it took 628.
- **The differential suite has native code come at any step of a run**
  (`DIFF_LATE`, otmof-ops/cig-script#256): every script, with a body for every
  function, and a step budget that ends right after. A night has it come at each
  of the first 300 steps. Of 50,756 such runs 49,508 went on in it, and none
  differs from the tree-walker.
- **The compiler has cig's heap** (otmof-ops/cig-script#381). The static
  `cigcompile` and `cig-cherry` for Linux ran on musl's allocator, which gives
  every large block back and asks for it again, and on musl's `memcpy`. They
  have what `cig` itself has had for a while. Compiling cigo's 20,664 lines
  takes 0.60 of the machine's cycles, `nbody` 0.57, and 75 mostly tiny
  programs 0.84 in the mean.
- **`cigcompile bench --count VALGRIND` counts what each program executes**, and
  the gate on pull requests reads it (#161). A row over the limit that does no
  more work than `main`'s lies elsewhere in memory: it is said and not gated.
  Three rows failed a pull request by 5 to 6% that executed the same
  instructions to a tenth of a percent, while the whole set had not moved.
- **Between what knows cig and what makes machine code lies an IR of our own**
  (#144; decision 0011, steps O2a and O2b). It is the first step to a back
  end of cig's own, and nothing a user has changes: over 214 scripts, for both
  machines, with and without a profile, the machine code is the same, byte for
  byte.
  - Both emitters say what the machine is to do in it. Cranelift stands behind
    an interface that a second back end can take the place of.
  - What it means is written down as an interpreter. Random functions, with
    any way from any block to any other, are run by it and as machine code,
    and what they return, leave in memory and call has to be the same.
  - Whether that sees anything is a test too. Sixty-one faults a back end may have
    are planted one at a time, from a shift that forgets the sign to a NaN
    that is less than a number, and each has to be found.
- **Making machine code costs what there is to compile** (#144, study B1).
  Where the time of a compile goes was measured, and three things in it had
  nothing to do with the code that came out:
  - which registers a way out has to write was worked out for every pair of
    instructions and registers. On a script of 13,000 lines that was half of
    everything. It is worked out along the ways there are.
  - Cranelift's verifier ran five times over each function in the compiler a
    user has. It runs in every test build and in debug builds, and on typed
    entries.
  - `cig-cherry --versions` read its own file of 19 MB into memory to hash it.
    It hashes it a piece at a time, with the hash `cig` takes of the file it
    starts (BLAKE3), so that `cig` can see the two are one.

  The machine code is the same, byte for byte. Over 26 programs making it
  takes 0.76 of the cycles, on the long script 0.72, and `--versions` 0.36.
- **The differential suite takes a list of back ends** (#144, P3):
  `DIFF_BACKENDS=<name>,<name>` builds and warms every script with each,
  holds each run to the interpreter and to the first back end's counts of
  native code, and the bytes to each other where a name is given twice.
  `docs/what-a-back-end-emits.md` (P4) is the list of
  everything a second one has to give before it can be the default.
- **`and`, `or` and `not` in a condition are jumps in machine code too**, with
  the cig-script this compiler is built from (otmof-ops/cig-script#376). A loop
  that ends on `x * x + y * y > 4 or n == 50` made a truth value for each part
  and tested it again. `mandel` takes 15% fewer machine instructions and 6%
  fewer cycles.
- **A call the runtime is seldom asked to make moves nothing out of a machine
  register any more** (#152; decision 0014). Behind nearly every instruction
  of native code lies a call for the case it does not cover. Those calls are
  hardly ever made, and the values that lived past them went to the stack for
  them in every turn all the same. They go through a small function now that
  keeps every register. `mandel` takes 28% fewer cycles, a list summed by its
  index 20%, the game of life 17%, `nbody` 5%; over 43 programs and loops it
  is 3.1% fewer, and 3.9% fewer instructions.
- **A row with a name, and what a function captured, stay where they lie**
  (#150; decision 0013, amended; interface 6 of cig-script's `cig-native`,
  otmof-ops/cig-script#375).
  - `roll r = rows[i]` and then `r.x`, `r.y`, `r.y += 1`: nothing gives the
    row to its variable until something wants it there. `rows[i].x += 1` is
    136 machine instructions a turn where it was 1,321, `grid[i][1] += 1` is
    133 where it was 1,725.
  - A function that works on a list declared around it reads and writes it
    as one that was handed the list. A captured number that is counted up
    (`k += 1`) is 45 instructions where it was 652.
  - Compiled, `nbody` runs in 0.59 of its bytecode's cycles (0.70 before),
    `richards` in 0.34 (0.37), `fannkuch` in 0.30 (0.33), and 200 particles
    kept as records in 0.32, where they took 1.59 times what their bytecode
    takes.
  - What machine code knows of a list or a map is kept in the machine's
    frame and no longer in registers it had to share: 3.6% fewer cycles over
    23 programs and loops.
  - The random programs of `DIFF_NESTED_RANDOM` name rows and lists, and
    work on captured ones that another function writes.
- **A value inside a value is read and stored where it lies** (#150;
  decision 0013; interface 5 of cig-script's `cig-native`,
  otmof-ops/cig-script#373). `rows[i].x`, `grid[y][x]` and `m.rows[i].l[k]`
  gave each list and map on the way to a register, which only the runtime
  can do, for one read. Native code looks at them where they lie now, and
  keeps what it learned of a row for the next statement that goes the same
  way: in a loop over `x`, `grid[y]` is asked for once.
  - **It was the one kind of statement on which native code lost to its
    bytecode.** `a = rows[i % 4].x` is 88 machine instructions a turn where
    it was 259 (248 on bytecode), and 40 where the row stays the same.
    `richards` runs in 0.37 of its bytecode's cycles, where it took 1.09. The
    product of two matrices went from 1.21 to 0.32, the game of life from
    0.68 to 0.34.
  - **An index is known by what it is computed from:** `grid[(y + 1) % h]` is
    one row in every turn of a loop over `x`.
  - **A text, a list or a record read out of another** is shared by its
    address, from an access, from a plain read and by a `for` loop's item.
  - **The differential suite has a third family of random programs**
    (`DIFF_NESTED_RANDOM`): lists and records that lie in one another, whose
    rows are replaced, grown, shrunk and laid in two places under the
    statements that read them. Audited bodies ask the runtime again at every
    view they take to hold.
  - `cig-cherry --versions` says `interface 6` (5 with this change, 6 with
    the one above): a cig of an older interface does not take this
    compiler's code, nor a cig of 6 the code of an older compiler.
- **`cig-cherry --auto` holds back only for savings that may not come**
  (decision 0010, "How much of a saving is believed"). A saving had to be
  1.57 times its cost, a margin that two programs had set which save twice
  what is predicted. Nine predictions in ten are at most 1.19 times what is
  counted, and that is the margin now. A script like `richards`, with much
  code beside a short run, is compiled by its own runs: it pays from 14 runs
  and was refused at 18.

- **`cigcompile bench --auto` waits until a script's own runs have decided
  which way it goes** (otmof-ops/cig-script#372, its decision 0012). A cig
  times its runs with the native code they had compiled and without it, and
  keeps to the faster. The `run` side is timed after that.
  - **After its settling runs, `run` goes on while cig says a timing is
    open** (`timings_open` in `cig --json tin`), 100 runs at the most, and
    the report says how many each program took: `deciding_runs` in the JSON
    and a line under the table. The `warmed itself` column has one answer
    more, `and back`: the runs had the script compiled, were slower with it,
    and cig runs its bytecode.
  - **`bench/auto.toml` was measured again.** `cig run` is at 1.03, 1.05 and
    1.04 of the best path over the 25 programs in three runs, and `richards`
    is at 0.96 to 1.00 of its own, where its native code is at 1.09 to 1.11.
    The row of `regex-ish` went. Three rows of aarch64 alone came, from the
    nightly on GitHub's runner: `orchestrate` under `run`, and `fannkuch` and
    `richards` as a build.
  - **The differential suite takes scripts through a trial.** A program of
    `bench/compute` whose first five runs have not decided runs on, up to
    twelve times, each run drawing the way it goes, and each is held to the
    tree-walker (`tests/differential.toml`, `both`).

- **Registers of 16 bytes** (otmof-ops/cig-script#369; interface 4 of
  cig-script's `cig-native`). A value in cig is two words where it was
  three, so what a body reads and writes lies 16 bytes apart. The generator
  asks `cig-native` for the layout, and nothing in it changed: a body is as
  long as it was and names other offsets, and one that indexes a list is 2
  to 4 bytes shorter. Timed in turn with the pair before, over 25 programs,
  a script that has warmed itself takes 0.88 of the cycles it took, and a
  plain build 0.88. `cig-cherry --versions` says `interface 4`: a cig of
  interface 3 does not take this compiler's code, nor a cig of 4 the code of
  an older one.
  - The pinned cig also starts in 0.79 of the time
    (otmof-ops/cig-script#370), and a compiled program in 0.94.
  - `bench/auto.toml` was measured again on this pair. `cig run` is at 1.03
    of the best path over the 25 programs, where it was at 1.05, and four of
    its rows went.
  - `docs/research/data/plan-costs` has three programs more: a field of a
    record in a list read and written, and a list in a list (#150).

- **No program carries bytecode its runtime cannot read** (`E1012`,
  decision 0012). A cigcompile built from this repository between two
  releases of cig writes the bytecode of cig's source, and cig 1.26.0's
  release reads the one before it. The two have one version, so a plain
  build took the release's runtime and made a program that ended at its
  start (`E1050`). A cig now says in its own bytes which bytecode it
  reads, beside the stages it runs, and a build asks. On a runtime that
  reads another one a build with no `--stage` is a stage `a` program,
  which works, with a note that says why and which runtime gives more;
  `--stage b` and `--stage c` are refused with nothing written. `fetch`
  and `targets` say it too, and `bench --auto` times such a build and does
  not judge it. `src/digests.rs` carries the bytecode of the release it
  pins. In a release the two agree, and a test holds that
  wherever the pin is a tag. CI builds the pinned cig's static runtime
  for the Linux budgets where no release has it.

- **`cigcompile bench --auto` times a script that has warmed itself, and
  the differential suite runs one** (otmof-ops/cig-script#339, phase 3).
  A cig that has its scripts compiled by their own runs is measured as
  a user meets it.
  - **`run` settles until the script has warmed itself.** `cig-cherry`
    is put in the `run` side's home as in `warmed`'s, its settling runs
    have `CIG_WARM=wait`, and `--settle` defaults to 5 where it was 3,
    which is what a script longer than 4 KiB takes: the tree-walker, the
    lowering, the VM's first sampled run, the run that asks a compiler
    and waits, and one run on what was kept. (A shorter one asks in its
    second run.) Every
    timed run of every side has `CIG_WARM=off`, so none starts a
    compiler. The caller's `CIG_WARM` and `CIG_PROFILE` reach no side.
    With no `cig-cherry` beside the compiler `run` runs all the same.
  - **The report says which programs warmed themselves,** as cig says
    it (`cig --json tin` before the timed runs and after them, `cig
    __feedback --kept`): a `warmed itself` column beside `run` (`yes`,
    `nothing pays`, `no`, `FAILED`, `CHANGED`, or a dash for a cig that
    does not say), the programs by what was said, and a count in the
    conditions. `--json` has `self_warmed` for each program and for
    the run, and `settling_warm` and `timed_warm`.
  - **The differential suite leaves scripts to warm themselves.**
    Wherever the warmed way runs, each program of cig's `bench/compute`
    is run five times with nothing asked of it but `cig run`, and each
    run is held to the tree-walker: output, exit status, files, record
    and engine. The programs that had themselves compiled, and those
    whose fifth run ran native code, have floors
    (`[self_warmed]` in `tests/differential.toml`). `DIFF_WARMED=self`
    runs these rows alone.
  - **`DIFF_PROFILE=some`:** one more build from each script's recorded
    profile, the plan's typed entries and bodies with a seeded half of
    what the rule of volume would weigh left out, as `--auto` leaves
    out what does not pay: a function with machine code calls one with
    none, and the other way round. The seed is the script's name's;
    the log says it with what was left out. Counted, with a floor, in
    CI's suite leg.
  - **`bench/auto.toml`** was measured again, three runs of the whole set
    on the pair this repository pins. Over the 25 programs `cig run` is at
    1.05 to 1.06 of the best path and a plain build at 1.01 to 1.02, where
    bytecode is at 1.42 to 1.46. Of its seven rows six are the 0.2 to 0.5 ms
    by which `cig run` starts slower than a compiled program (`deltablue` is
    too short to be sampled besides), and one is a plain build of `nbody`,
    which has no profile. The five rows of `first` are cig 1.26.0's alone:
    the cig after it lowers a short script in its first run.
  - `cig_codegen::script_section_leaving` is new and hidden from the
    documentation: the way in the suite builds that through.

- **A record's field is read and written with no multiply** (decision
  0008; interface 3 of cig-script's `cig-native`). The cell the runtime
  keeps for a field instruction says how far the field's value lies from
  the map's first; it said the field's place, which machine code multiplied
  by a step it asked for with each map. `richards`, warmed, runs 0.888 of
  its bytecode's instructions where it ran 1.004 on the same cig, `nbody`
  0.341 where it ran 0.366. `cig-cherry --versions` says `interface 3`: a
  cig of interface 2 does not take this compiler's code, nor a cig of 3
  the code of an older one.

- **A body stores a register where the frame lacks it and somebody reads
  it again, and nowhere else** (decision 0008, "What is stored, and
  when"; otmof-ops/cig-script#339). Machine code keeps numbers in machine
  registers and wrote every one of them to the frame each time it asked
  the runtime for something, and each time a loop turned. Now a register
  nobody reads again stays where it is, one the frame has already is not
  written again, and a loop that asks the runtime at every turn has its
  limit, its step and whatever else it only reads written once, on the
  way in.
  - The 25 programs of cig-script's `bench/compute`, each warmed from the
    profile of its own runs: `mandel` runs 0.81 of the instructions it
    ran, `loop` 0.90, `richards` 0.93, `nbody` 0.94, `sieve` 0.95,
    `fannkuch` 0.96, `strings`, `deltablue` and `regex-ish` 0.97; the
    other 16 are between 0.99 and 1.00.
  - The machine code is smaller: the body of a loop that sums ten numbers
    1,178 bytes (1,479), `mandel`'s 15,888 (24,640).
  - `CIGCOMPILE_BODIES=every-audited` builds bodies that compare the frame
    with the machine register at each store they leave out, and
    `DIFF_AUDIT=1` has the differential suite build its test programs so,
    as CI does.
  - `cig-codegen` 0.3.0: a kept entry of another generator is told apart
    by it.

- **What seven builtins give is known** (`len`, `int`, `math.floor` and
  `math.ceil` an int, `float` and `math.sqrt` a float, `bool` a bool): a
  body holds their results in machine registers with no tag compared. A
  test calls each on a value of every kind.

- **Calls and literals that name their operands in a list are compiled**
  (otmof-ops/cig-script#364). `callm.l`, `callb.l`, `interp.l`, `listof`
  and `mapof` are each one instruction the runtime runs where the frame
  stands, `math.sqrt` of a listed operand is a machine instruction, and a
  profile's record of a listed receiver says of it what a `callm`'s does.
  What an instruction reads is asked of cig's own bytecode crate
  (`registers_read`), the table its verifier trusts; the compiler's copy of
  that table is gone.

- **`cig-cherry --auto`: only what pays is compiled** (decision 0010,
  "What pays"; otmof-ops/cig-script#339, phase 3). With `--profile`,
  `entries --auto` and `bodies --auto` read from the profile how often
  each loop turns in a run, and leave out every function whose machine
  code does not save 1.57 times what it costs to carry, and everything
  where sixteen runs' saving does not pay for the warm.
  - What is kept is compiled as without `--auto`: a body is the same
    bytes. A typed entry that compiled code calls is weighed with its
    caller, and goes when its last compiled caller does.
  - Where nothing pays the answer is a section with no code that names
    the module, with status 0.
  - `--report` adds a line a function (`fn3 auto saves 12,300,000
    carries 8,620: compiled`) and one for the script (`auto saves ...
    carries ... costs ...: pays`).
  - `--versions` has a line `auto 1`, before `image`.
  - A profile measured with a quantum of 0 has no volume, and nothing
    is compiled from it.
  - `cig_codegen::script_section_auto`, `body_section_auto`,
    `volumes`, `Judged`, `Weighing`, `Turns`, `Figures` and `FIGURES`
    are new; `crates/cig-codegen/examples/volumes.rs` prints the turns
    a profile gives each loop.

- **The plan weighs a loop by what a profile says its operands are, and
  leaves out the typed entries that cost more than they save**
  (decisions 0008 and 0010; otmof-ops/cig-script#339,
  otmof-ops/cig-compile#139).
  - **A site a profile tells.** Where a profile's record says a site's
    operands are ones its inline form never covers (two strings at
    `==`, `<` or `+`, two lists at `+`, a map read or written by a
    string, a method of a map), the plan weighs the site at its own
    measured figures, and a loop that would run slower than its
    bytecode gets no machine code in the first build made with the
    profile. With no profile the plan is what it was, and the code of
    a site does not change.
  - **No typed entry for a function too short to pay for the call
    into it:** one call runs 8 bytecode instructions or fewer, nothing
    compiled calls it and it calls nothing compiled. `--report` says
    `one call of it runs 2 instructions and nothing compiled calls it:
    the call into a typed entry costs more than the entry saves under
    9`.
  - **No body for a function whose every call goes to its typed
    entry.** `--report` says `every call of it in the module goes to
    its typed entry, so it gets no body`.
  - **The figures for entering a body are the measured ones:** `enter`
    137 (250), `begin` 124 (70), with `turns` 12 (20) so that the
    charge a turn stays 15. A function's straight code gets a body
    from 15 proven instructions on, not 11.
  - Both rules of the typed entries are the plan's: `--rule every`
    compiles every specialization that qualifies and gives every
    function a body, as before.

- **A build learns from what the last one lost** (decision 0010,
  section 5; otmof-ops/cig-script#339). `cig cherry warm` compiles from
  the profile cig keeps of a script, and that profile says what the
  native code of earlier builds lost. `cig-cherry` reads it:
  - **Profile format 2.** `--profile` reads `cig_native::profile`'s
    format 2, and `cig-cherry --versions` says so in a new line,
    `profile 2`, after `interface`. A profile of another format is
    refused with both numbers (`the last N bytes of standard input are
    a profile of format 1, and this compiler reads format 2`).
  - **A profile is taken as cig hands one over:** with no judging and
    no maker's name, which are the bytes the hash in a kept entry is of.
    One that has either is refused with status 3.
  - **A `left` at a pc:** no register is held on a guess across that
    pc. **A `closed` resume point:** its region (the innermost loop
    that holds it, or from a pc outside every loop through the first
    loop after it) is compiled with no guess, and where the profile
    gives no guess there to drop, the region is the interpreter's,
    with no machine code and no way in. **`lost` 2:** no guess anywhere
    in the function, and every closed region is the interpreter's.
    **`lost` 3:** no body. Where the plan is left with nothing that
    pays, its own rule gives the function no body.
  - **No build is less careful than the last.** A profile that says
    more, in marks or in a site's sets, never brings back a guess, a
    held register or a region the interpreter has. `tests/marks.rs`
    holds it over 2,000 pairs and more of random profiles that grow.
    Which pcs are machine code is the plan's answer to what is left,
    and is not held: decision 0010 says what that costs.
  - **`--report` says what a mark took,** after the function's line:
    `fn2 body 412; R3 is held on no guess: a guess left at pc 12`, or
    `fn5 none: 3 builds of it lost, so it gets no body`. The library
    has the clauses in `BodyOutcome::narrowed`, and what a build is
    laid out as, before any code is made, in `cig_codegen::built_from`.
  - With no profile, and with a profile that holds no mark, every body
    is byte for byte what it was.
  - The differential suite builds each script from its recorded
    profile with marks (`DIFF_PROFILE=marks`: every third resume point
    closed, a `left` at every guess's pc; with a body for every
    function, with the plan's bodies, and with two lost builds of
    every function).

- **The generator compiles `callf`, and declines what it does not
  know** (otmof-ops/cig-script#339). cig's bytecode gains `callf A, B,
  K`: a call of a `pull` that captures nothing, by the index its
  function's table of callees holds at `K`, with no function value
  read. `cig-codegen` reads the same bytecode, so it learns the
  instruction:
  - A `callf` is a call. The pc after it is a resume point and starts a
    block; it reads its arguments `R(A+1..=A+B)` and never `R(A)`; it
    writes `R(A)`; every register above `R(A)` is undefined after it;
    its third operand names the callee and is no row of registers. A
    body leaves it to the VM's own loop or carries it in a stretch, as
    it does a `call`.
  - **The plan weighs a carried `callf` at a figure of its own,**
    `carry_index`, which is 0 where a `call`'s `carry` is 40. Counted
    with the kit of `docs/research/data/plan-costs` (two programs more,
    `micro/callf.cig` and `micro/call-value.cig`): a `callf` carried in
    a stretch costs 290 machine instructions a turn beyond the
    interpreter's, where a stretch of one instruction that is no call
    costs 299; the same call through a function value costs 465. So a
    loop of twelve plain instructions and a `callf` is machine code
    around the carried call, where a `call` there needs fifteen. No
    program of the compute set changes its plan; four functions of
    cigo's `orchestrate.cig` gain a body.
  - `R(A)` is no longer read at the call, so a value left there is
    dead before it. A body that holds a register on a guess does not
    store such a value before the call, and a profile's record at a
    `callf` (its callee) keeps no register from being held: the result
    is held on the type its readers saw, behind the compare where it
    comes back from the frame.
  - A `pull` that names itself, and two that name each other, have no
    upvalue any more. Which functions get a typed entry does not
    change (an entry was always made from the call by name); the
    functions' bytecode loses the instruction that loaded the callee.
  - **Every opcode has its answer in one list with no fallback**
    (`ops::answer` in `cig-codegen`): a form, the interpreter, a call,
    the frame's end, or declined. An opcode the bytecode gains is a
    compile error there until it is listed, where before it would have
    been compiled as an instruction that does nothing special: no
    resume point after a call, no register forgotten. A function that
    holds a declined instruction gets no body, and its reason says
    which: ``it holds an instruction the generator does not know
    (`callf` at pc 27)``. No opcode is declined today;
    `cig_codegen::bodies_declining` is how the tests hold the decline
    to `callf`.
  - Tests: a `callf` in a native loop carried under the body turn by
    turn, with what machine code held in the frame when the callee
    runs, and the body left at it where the runtime cannot make the
    frame; a result held on a guess from a profile that saw the callee,
    and its leave when the callee answers another type; a value in
    `R(A)` that nobody reads; every call of a script of typed functions
    a `callf` whose callee has its typed entry; the decline. Each was
    seen failing against a planted fault.

## 0.6.0 — 2026-12-23

`cigcompile build` makes native code. With no `--stage` a build is the best
the script, the target and the runtime allow, and the runtime it fetches, cig
1.26.0, runs stage `c` programs on Linux. Against 0.5.1 and the runtime that
one fetches, each with no flag, the 21 compute programs of cig-script's
`bench/compute` run 0.27 of the instructions and take 0.30 of the time, every
one of them faster; `hello` starts in 0.85 of the time.

- **`--stage c` is native code or an error** (`E1011`) that names the runtime
  and a way out. It was a stage `b` program and a note.
- **Loops become native code, not only functions on numbers:** `for`, fields of
  records, list elements, pushes, upvalues, calls left in the middle of a
  loop, with a plan that leaves a loop to the VM where native code would not
  pay.
- **`cig-cherry`** is the same code generator for a script you run and never
  build: `cig cherry warm script.cig` compiles what the script spends its time
  in and keeps it, signed, for every later run. It takes a profile of the
  script's values and holds them in registers where the profile says they
  keep their type.
- **`cigcompile bench --auto`** holds what a user gets without asking to the
  best path cig has, program by program.
- **The differential suite runs every script on cig and as each stage's
  program,** with native code everywhere it has a form, and warmed, and holds
  them all to one answer; a night of generated programs does the same.

- **Native code in a function that captures a variable pays**
  (otmof-ops/cig-script#335). The runtime ran nothing of such a function
  on its fast path, so what a body handed back cost ten times what it
  costs elsewhere, and the generator did not ask for the fast path there
  at all. cig now runs every instruction that names no captured register
  on the fast path (otmof-ops/cig-script#354, otmof-ops/cig-script#358),
  and the generator asks for it by the instruction, with the runtime's
  own list of the registers one names (`cig_bytecode::names_register`).
  - A script whose hot loop stands in such a function (200,000 turns,
    arithmetic and two fields of a record), in counted instructions:
    warmed, 808.6 million before and 40.4 million now, where the same
    loop in a function that captures nothing takes 40.4 million; on its
    bytecode, 725.8 million before and 130.3 million now. Native code
    there cost more than the bytecode it replaced.
  - `cig-codegen`'s reason for a function it leaves to the bytecode names
    the first thing in source order, which for a counter is now the
    variable the closure shares and not the closure: cig makes a `pull`
    where the last name it reads is declared.

- **`cig-cherry --versions` ends with `image`, the sha256 of the
  executable that answers** (otmof-ops/cig-script#338). cig uses native
  code only where the compiler that made it is the one it trusts, which
  it knows by the compiler's file and by this answer. Where what `PATH`
  finds is a launcher whose own file never changes, this line is what
  tells `cig cherry warm` that the compiler behind it did (decision
  [0009](docs/decisions/0009-how-cig-cherry-runs.md), point 3). Tests:
  the line is the hash of the file that ran, and two compilers behind one
  launcher differ in it and in nothing else.
  A second new line, `profile`, says which format of profile it takes, so
  a cig that keeps another can say so before it hands one over.

- **A release has `cig-cherry`,** the compiler `cig cherry warm` starts,
  for Linux on x86-64 and aarch64: `cig-cherry-<version>-<machine>`, with
  its checksum and a build attestation. Until now it had to be built from
  this repository.

- **A release's jobs no longer write to the release at once.** Each build
  rewrote the release's text as it added its asset, which failed one of
  eight on cig-script's v1.26.0. The notices job makes the release, and a
  build only adds its files, trying again where GitHub refuses. And a dry
  run of a release builds every target again: its builds were skipped with
  the check that only a tag runs.

- **cig 1.26.0.** `Cargo.toml` and `fuzz/Cargo.toml` pin `cigscript` at
  the tag `v1.26.0`, `src/digests.rs` has that release's checksums as
  `ci/digests.sh v1.26.0` writes them, and the bench nightly asks for its
  runtime. Its Linux runtimes run stage `c` programs, so a build with no
  flag makes native code there with nothing to pass, and the rows of
  `bench/auto.toml` that excused 1.25.0's release are gone. That cig
  copies a captured variable nobody writes after the closure took it, keeps
  a script's native code to the compiler that made it (entry format 3), and
  drops a value nested millions deep in a loop. The differential suite on
  it: 3,181 rows on its scripts and 3,318 on random programs the same, none
  different.

- **A build with no `--stage` makes the fastest program it can, and
  `--stage c` is native code or an error** (otmof-ops/cig-script#339,
  phase 1; #31).
  - **No flag:** stage `c` where the target loads native code (Linux on
    x86-64 and aarch64), its runtime runs stage `c` programs and
    something of the script compiles to it; else stage `b` where the
    script lowers; else stage `a`, with the note that names what did
    not lower. Before, no flag made stage `a`. The `compiled` line and
    `--json`'s `"stage"` name the stage made, and the bytes are the ones
    a build asking for that stage writes.
  - **A runtime that runs no stage `c` program** (cig 1.25.0's release
    runs `a` and `b`): with no flag, a script that would get native
    code is a stage `b` program with one note naming the runtime and a
    way to get native code. A script with nothing to compile, and a
    target that loads no native code, are said nothing.
  - **`--stage c` is refused with the new `E1011`** (exit 3, nothing
    written, a program already at `--out` untouched) where the target
    loads no native code or the runtime runs none. Before, it made a
    stage `b` program and said so in a note. For a target, the refusal
    comes before a runtime is fetched. A script with nothing that
    would run faster as native code still builds, as the stage `b`
    program with its note.
  - **`cigcompile targets`** prints the best stage a build with no flag
    makes for each target, where it printed `stage A` for all of them;
    `--json`'s `"stage"` is now the lower-case letter a build's own
    `--json` uses (`"b"`, where it was `"A"`).
  - **`cigcompile fetch`** says which stages the runtime it keeps runs
    (`runs stages a and b`; `--json`: `"stages": "ab"`).
  - **`src/digests.rs` carries `STAGES`**, the stages the pinned
    release's runtimes run, written by `ci/digests.sh` from the Linux
    x86-64 asset's own mark and held to the asset by a test.
  - The build index no longer takes a program an earlier cigcompile
    noted under no flag or under `--stage c` as up to date.
  - **`cigcompile bench` says the stage of each program** it built, in
    its table and in `--json` (`"stage"` a program, where the whole run
    said `"A"`): it builds as a user does, so its compiled side is now
    stage `b` or `c`. `--timings` has a row for the bytecode and native
    code, which was in `other`.
  - `--check` refuses a `--stage c` that no build for the target could
    make.
  - The differential suite builds every case with no flag too, and holds
    the program to the bytes of the best stage it was compared at.
  - The pinned cig moves to `f501be5`, which registers `E1011`; so does
    the fuzz crate's, which #145 had left behind, and a test now holds
    the four files that name the pin to one commit.
  - The reasons are in decision
    [0012](docs/decisions/0012-the-stage-a-build-makes.md).
- **The suite sees the runtime give a wrong guess up**
  (otmof-ops/cig-script#279; decision 0010's fourth to sixth boxes are
  ticked). A guess that keeps failing closes its resume point, after
  which the bytecode runs the loop, and until now no test of a real build
  could tell that this had happened. cig's stats line now says it
  (`closed=`, otmof-ops/cig-script#342; the pinned cig moves to
  `97ad202`), and a compiled program writes the line too, so the
  differential suite reads it for the builds the plan makes from a
  profile that lies about one held guess, and holds them to a floor
  (`closing` in `tests/differential.toml`). Measured: 8 such builds, 2 of
  which closed a point, in 2 scripts; 3,021 rows the same, none
  different. The floor was seen to fail with the count held at none.
- **Held guesses pay: `nbody` warmed from a profile runs 0.3929 of its
  cold instructions** (otmof-ops/cig-script#279; decision 0010's sixth
  box, the rest of it), where warmed with no profile it runs 0.5645
  and where it ran 0.4625 with operand guesses alone. Changes to a body
  compiled from a profile, and none to one compiled without:
  - **A way out stores what is read again, and a way in compares it.**
    In a body that holds a guess, a register nobody reads before it is
    written is no longer stored before a leave, before a call of the
    runtime, or on the way back to a loop's first pc, and no longer
    compared at a landing or after the interpreter ran: a value that
    owns memory there is freed instead, after every compare. So a
    guess held for one read costs a compare and a load, and the value
    a guess failed on does not make the next landing leave when nobody
    reads it again. A loop `a = a + b` on two held values runs 25.00
    machine instructions a turn; on two proven ints it runs 25.01
    in a body that holds a guess elsewhere, and 33.00 with no
    profile.
  - **A value is held only where a recorded read is sure to follow.**
    A record says what its site read, and nothing of a value a test
    sent past the site: in `for x in items { if type(x) == "float"
    { t = t + x } }` the add saw floats alone, truthfully, and `x`
    held as a float failed where it is taken on every string. A value
    is now held only where each of its definitions that is guarded
    reaches a read with a record on every way; a loop is taken to turn
    once it is reached. Such an `x` keeps the operand guess at the add.
  - **The plan weighs a held guess.** It is made from the types the
    body is compiled from: an instruction on held registers is the
    proven form at its figure, and each result held on a guess costs
    its guard (3 instructions, measured) and a leave (756, measured) as
    often as a held guess is taken to fail. That rate, 1.4 in a
    hundred, is not measured: it is the share of comparison sites that
    saw more than one type in cig-script's decision 0003, borrowed. A
    site whose record has more than one tag holds nothing and is
    weighed as before. A profile can so change which loops get machine
    code, under the plan's own rule alone.
  - **Not in a nest that holds a loop the interpreter keeps.** Such a
    nest of loops is planned as with no profile, all of it, and so is
    a function whose own code holds such a loop. Weighed with held
    guesses, `spectral`'s two outer loops went native around their
    inner loop of calls and the program ran 1.26 of its cold
    instructions: the answer the plan's figures were fit three units
    clear of.
  - **Measured** on the 25 compute programs, by instructions, cold,
    warmed with no profile and warmed from a profile of the program's
    own run (cig-script `cc6beb4`): geometric mean over the 25
    0.6630, 0.6478 of cold (profile over warmed 0.9770); over the
    13 that keep native code 0.4537 and 0.4339. From a profile
    over warmed with none: `nbody` 0.6960, `deltablue` 0.8430,
    `fannkuch` 0.9887 (it was 1.0229: #137), `words` 0.9866,
    `regex-ish` 0.9912, `richards` 0.9933, `lists` 0.9956,
    `sieve` 0.9956, `spectral` 1.0000. No program that keeps
    native code is heavier from a profile than warmed with none (the
    most is `fib`, +46 instructions); of the 12 that keep none, whose
    three cases are one state counted three times, the widest
    difference is `maps`, +13182.
  - **The suite builds the plan's own bodies from a profile that lies**
    (`DIFF_PROFILE=plan`): the lies of `each`, one held guess at a time,
    compiled under `--rule loops`, where the runtime's give-up rule
    decides whether a body is entered. With every side (`DIFF_PROFILE=seen,lies,each,plan`,
    a body for every function, and every proven type checked): 3,021
    rows the same on the scripts, none different. 8 builds are made
    under the plan from such a lie; 6 scripts have one that runs a
    site of the lied guess as machine code (the floor is 4).
  - **The count of closed resume points is not in the suite.** The
    runtime at the pin says nothing of the points it closed: a compiled
    program writes no line of its native code, and the line a warmed
    run writes has no such count. On a runtime changed to count them,
    five one-statement loops whose held guess fails at every turn
    close one point each in the six runs made of them, with the output
    unchanged, and a run whose guess fails once in 64 turns closes
    none. After the close those runs take 1.16 to 1.32 of their
    cold instructions: the function keeps its body, and the VM reads
    it an instruction at a time.
  - **`cig_codegen::BodyOutcome` has `native`:** the pcs a body runs as
    machine code, which the suite reads to count a build from a lie
    only where a site of the lied guess is machine code.

- **`cigcompile bench --auto`: what a user gets, held to the best of
  every path** (otmof-ops/cig-script#339, phase 1). For each program of
  the set that computes something it runs three paths (`bytecode`: `cig
  run --engine vm` from a kept module with `CIG_NATIVE=0`; `warmed`:
  `cig run` after `cig cherry warm`, where there was something to warm;
  `compiled`: a stage `c` program) beside the two things a user gets
  without asking (`run`: `cig run` after `--settle` runs of it, default
  3; `build`: the program of a plain `cigcompile build`), all on one
  cig, each from a home of its own, run by run in turn, the first round
  thrown away, every output held to its `.expect` file.
  - **What decides** (`src/autogate.rs`, which runs nothing): a user
    side within 1.05 of the best path's median is `held`; over it, a
    Mann-Whitney test of the samples makes it `not significant` or a
    gap; a gap passes only while a row of the new `bench/auto.toml`
    gives its cause and the most it may be. A gap with no row, one past
    its row, or a user side that was not timed exits `1`.
  - **A row says when it was true:** it may name a cig `version` and
    the `stage` a build made, and fails the run when it applies and is
    no longer so. A row that covered nothing, and one wider than 1.5
    times what it covered, are said.
  - **Noise excuses a gap only where the samples overlap,** the best
    path's one slowest left out, and a run in which it excused more than
    half of what was judged says that it decided nothing and exits `4`.
  - **One cig:** `build` is judged only where its runtime is the cig
    the paths ran on, by sha256; else it is shown as `other cig`.
  - The three shortest programs are also run once in an empty home,
    `cig run` held to `cig run --engine vm` at 1.03.
  - `--cig` gives the cig the paths run on, `--known` another file of
    gaps, `--against` an earlier run's `--json` (a failing line then
    says what both of its sides were before); `--markdown` is the table
    for a job's summary and `--json` has every sample.
  - A new workflow, `auto-gate.yml`, runs it on x86-64 and aarch64 on a
    musl build of this tree: a fast subset on a pull request, the whole
    set nightly, cig's release nightly and when the pin changes. It is
    a report there, and fails no pull request, until the rows of
    `bench/auto.toml` have been measured on the runners.
- **The pinned cig moves to cig-script `cc6beb4`**, which has what held
  guesses need of the runtime: a body that leaves on a guess sets
  `cig_native::Context::LEFT_ON_A_GUESS`, and the runtime counts the
  leave as a miss of its body (otmof-ops/cig-script#333). It also brings
  `cig cherry warm --profile` and the cache entry's format 2
  (otmof-ops/cig-script#331), a compiled program's start reading its
  file in buffers made once (otmof-ops/cig-script#330), and `add_steps`
  counting down as the VM's arms do (otmof-ops/cig-script#337). Both
  workspaces move.
  - On the new pin, with a body for every function and every build from
    a profile (`DIFF_PROFILE=seen,lies,each`): 3,004 rows the same on the
    scripts and 3,733 on the 100 random and the 100 typed programs, none
    different; of the held guesses, 93 of 151 on the scripts and 249 of
    268 on the generated programs were built with a lie about them.

- **A body holds a register on what a profile saw of it**
  (otmof-ops/cig-script#279; decision 0010's sixth box, the mechanism:
  the plan's weighing of a held guess and `nbody` warmed over cold are
  measured next). Compiled from a profile, a body now keeps in a
  machine register a value the type pass proves nothing of, when every
  site that read it saw one type: an int, a float or a bool. What is
  computed from it is typed by the pass as from a proven register, so a
  float read from a field and multiplied is one compare where it is
  read and plain arithmetic after.
  - **Which registers.** The unit is one value of a register: the
    writes of it, or what the call left in it, that reach a common
    read. The lowering uses one register for a string in one statement
    and a number in the next, and those are two values here. The value
    is held when the sets of every operand site that reads it join to
    exactly one type a machine register holds. A method's record joins
    its receiver's set; a map a field is read from and a callee are
    never held; a read with no record takes any value. What the pass
    proves stands, whatever the records say. Nothing is held on a guess
    in a function with a `try` or a burn, of a register that carries a
    captured cell, or in the builds that keep every register in the
    frame.
  - **Where the type is compared.** Once just after the instruction
    that writes the value (its result is stored in the frame as before,
    then loaded), and where a body is entered, for each register it
    holds there. Where the interpreter or the runtime ran the
    instruction, the read back that follows is the comparison.
  - **A value of another type makes the body leave,** and that is a
    leave, not an internal error: `Stop::At` at an instruction
    boundary, with every register that was in a machine register
    written to the frame, the one that failed left as the instruction
    wrote it, the steps left written to the context, and the mark
    `LEFT_ON_A_GUESS` set, which the runtime counts as a miss of the
    body (otmof-ops/cig-script#333). At a landing nothing has been written. In a
    body that holds any guess every such mismatch leaves, since a type
    the pass derived may rest on the guess; a body that holds none
    still stops with `Stop::Defect`. No `steps` the body counted is at
    the leave's pc, so the step budget stays exact.
  - **A way back in.** In a body that holds a guess, the first
    instruction of each loop that is machine code is a resume point, so
    a leave inside a loop hands the interpreter the rest of that turn
    and the body is entered again at the loop's first instruction.
    The landing there compares every register the body holds at it, so
    where the value that failed is still in one of them the landing
    leaves once more and that turn is the interpreter's too. The
    plan's answers are not changed by a profile: which functions get a
    body is as it was.
  - **With no profile, nothing moved,** and a profile that gives no
    register a guess compiles what it compiled before. The fingerprints
    of bodies compiled with no profile and the test that holds `bodies`
    to `cigcompile build --stage c` are unedited.
  - **What moved for a build from a profile.** An operand that is now
    held is no longer tested at its site, so a value of another type
    there is a leave where the register is written or the body entered,
    and no call of `again` at the site. A site whose operand is not
    held (two sites saw two types of it; a list at an index) keeps its
    operand guess. `cig-codegen` stays 0.2.0: no generator that reads a
    profile was released before this.
  - **The differential suite lies about one held guess at a time**
    (`DIFF_PROFILE=each`, beside `seen` and `lies`). The generator says
    which registers a script's bodies hold on a guess from the profile
    its runs recorded (`cig_codegen::held_guesses`), and the suite
    builds the script again from that profile made to lie about one of
    them and nothing else: an int where floats were seen, a float
    where ints were. That body holds every other register truthfully
    and leaves on the one, which is where a leave has registers to
    write back. At most three builds a script: every held guess of up
    to three, and of more the first, the middle one and the last. The
    suite's 85 scripts hold 151 guesses in 43 scripts; 93 get a build,
    which adds 366 rows: 3,004 rows with a body for every function,
    with every proven type checked and with all three profile builds,
    none different, in 119 seconds here. A third floor in
    `tests/differential.toml` holds the 43 scripts (34), each counted
    only where the generator holds the register as the lie says. With
    held guesses a guess is compiled for 54 of the 85 scripts from the
    recorded profile and for 55 from the one that lies at every site,
    where the operand guesses alone gave 53 and 51.
  - Decision 0010 is amended in sections 2 and 4 with what the build
    settled (a held guess is of one value of a register; a leave writes
    back every held register but the guarded ones, `iternext`'s count
    among them), and decision 0009 with what a profile now changes.

- **A result the runtime wrote just before two ways meet is no longer
  overwritten (#140).** A wrong answer in stage `c` programs and warmed
  runs, with no profile, since registers of proven type are held in
  machine registers. Where an instruction's result has a proven type (a
  comparison's or a `not`'s bool) but its inline form does not cover
  its operands (two strings, a list), the runtime or the interpreter
  runs it and writes the frame. When that instruction was the last
  before a pc two ways meet at, and the register holds something else
  on the other way, the body then stored the register to the frame from
  its machine register, which on that path never held the result: the
  answer became whatever the machine register held before, `false`
  where nothing had been there.
  - **What it looked like.** `if c { x = s == t }` with two strings,
    `x` holding something else before: `x` came out `false` for equal
    strings. The same for `<`, `<=` and `not`, and in a loop, where the
    turn that skipped the statement meets the one that ran it at the
    `forloop`: there the plan's own build was wrong, not only the
    suite's build with a body for every function.
  - **The fix.** Where the runtime or the interpreter ran the one
    instruction and the body goes on inside that instruction's block,
    every register the instruction wrote that is held on the way to the
    next pc and not at it is read back from the frame, its tag held to
    its proven type, as the registers the next pc holds already were
    (`after_run` in `crates/cig-codegen/src/body.rs`). The inline path
    is untouched.
  - **What moves.** Only bodies that have the shape, and in them only
    the path where the runtime ran the instruction: a compare and a
    load more for each such register. `cig-cherry entries` answered
    161 scripts (the bench programs, the corpus, cig's examples and
    test scripts) under either rule and for either machine before and
    after: of 644 answers 8 differ, in three scripts. Under the plan
    only the new corpus script's; with a body for every function also
    cigo's `orchestrate.cig` and `run.cig`, which have the shape in
    code the plan leaves to the bytecode. The fingerprints the tests hold
    (ten bodies with no profile, `sum_loop`, the guessed add) are
    unedited, and `cig-codegen` stays 0.2.0: no guess compiles to other
    code and the rule that picks bodies is the same.
  - **A script warmed before this keeps the code it has.** An entry
    kept by a `cig-cherry` from before this fix is loaded as it is
    until `cig cherry warm` is run on the script again: the entry
    records the generator that made it, and that is not compared when
    it is loaded.
  - **Tests.** On a real frame, `not` of a string before a join with
    the runtime writing `true` and `false` through `quick` and through
    `again`, with every register in the frame and with registers held
    agreeing; it failed before the fix. The differential suite's own
    corpus gains `join-after-runtime-write.cig`, the script forms the
    lowering emits the shape for: before the fix 8 of its 15 rows
    differed, stage `c` as built among them, and none after.

- **Guesses from a profile, measured on cigo** (otmof-ops/cig-script#279).
  Decision 0010's third box is ticked. With a body for every function,
  cigo's thirteen commands fail 93.2 guesses in 1,000 of the steps the
  bodies count, from nothing and from a profile alike: every failure is
  at a site the cap gives no guess (a comparison and jump on strings,
  49.6%; a field, 35.1%; a map read by a string, 8.7%; a `+` of lists
  or strings, 5.0%), and the 61 sites a profile can guess never failed
  from nothing. The guessed code runs: a profile made to lie at its
  number sites adds 39,086 misses at 40 sites, and the plan's bodies
  give 16 resume points up, with the output unchanged. The figure first
  published for a guess made from nothing, 1.4 a step, counted only the
  steps a body counted at its return; the counts of bodies, entries and
  failures are the same today to the digit.

- **`cig-cherry` takes a profile, and compiles what a run saw**
  (otmof-ops/cig-script#279; decision 0010's third box, but for its
  measurement). `bodies` and `entries` take `--profile <N>`: the last N
  bytes of standard input are a profile of the module, in the bytes
  `cig __feedback --profile` writes, and the module or the script's
  text is what comes before them. With one, an arithmetic, comparison
  or index instruction that saw one type an operand is compiled for
  that type alone, behind a test of it.
  - **With no profile, nothing moved.** Standard input is read as it
    was, and every body is byte for byte the body it was. A test holds
    ten bodies whose operands are of unknown type, the sites a profile
    can change, to fingerprints taken from the generator as it was, for
    both machines; and once, on the way, `entries` answered the 152
    scripts of the bench programs, the corpus and cig's examples and
    test scripts with the bytes the compiler before this change
    answers, under either rule and for either machine (608 answers). The test that
    holds `bodies` to `cigcompile build --stage c` is unedited.
  - **Which sites get a guess.** One whose record holds exactly one
    type for each operand, for a pair the generator has code for: two
    numbers at `+ - * /` and an ordering, two ints at `%`, an int or a
    float at a negation, any two of null, a bool, an int and a float at
    an equality between two values of unknown type, and a list read or
    written by an int. A site with no record, with two types in a set,
    or with a pair that has no code (two strings at a `+`, a map read
    by a string) is compiled as before, and so is every field, call and
    method call. What the compiler already proved of an operand stands,
    whatever the profile says of it.
  - **A guess that fails asks the interpreter at once.** Code compiled
    with no profile asks the runtime's `quick` first, which neither
    counts nor reports, so a guess gone stale would cost a call at
    every execution and be built the same again. At an index the test
    is of the index and, where the list's elements are not in view, of
    the list. An element that is a string, or an index past the end, is
    no failed guess, and keeps `quick` first.
  - **Nothing else of a body changes.** The result is stored in the
    frame as before (no register is held on a guess), the plan picks
    the same functions, and a body is entered at the same places. A
    typed entry has no guess.
  - **What is refused,** with status 3 and one line: a count larger
    than standard input, bytes that do not read as a profile
    (`--profile 0` among them: no profile is said by leaving the option
    out), and a profile of another module, with both hashes. For
    `entries` the module is the one the text lowers to, which the
    footer names.
  - **The generator's version moved:** `cig-codegen` 0.1.0 to 0.2.0, so
    `cig-cherry --versions` says
    `generator cigcompile-0.5.1+cig-codegen-0.2.0+cranelift-0.137.3`.
  - **The differential suite builds every script from a profile**
    (`DIFF_PROFILE=seen,lies`, on in CI and in the nightly where native
    code loads): once from the profile its own runs record, and once
    from that profile made to say, of one side of each operand site,
    what that side never saw (the left at an even pc, the right at an
    odd one), so that every guess it gives fails, some at their first
    test and some at their second. Each is a stage `c` program with a
    body for every function, held to the tree-walker in every mode and
    through the step-budget sweep, and held to have the bodies and
    resume points of the build from no profile: a profile changes only
    the code. Over the suite's scripts each adds 332 rows and about 6
    seconds: 2,605 rows, none different. 84 scripts record a profile; a
    guess is compiled for 53 of them from it and for 51 from the one
    that lies, and two floors in `tests/differential.toml` hold those
    counts (42 and 40). Over 100 generated and 100 typed generated
    programs, both builds: 3,235 rows, none different; 185 of the 200
    get a guess from their profile, and 185 from the one that lies. The
    profile `__feedback` writes names the module `cig run` keeps
    (lowered under `""`), where a program's is lowered under its file's
    name, so the suite hands `cig-cherry` the kept module and builds
    the program around it.
  - Decision 0009 is amended with the framing. `cig cherry warm
    --profile` hands a profile over (otmof-ops/cig-script#331, after
    this repository's pin); failed guesses a step on cigo and the
    compute programs warmed with a profile are measured next.

- **A night of generated programs fails only for what it compared**
  (#119). Over the fourteen nights to 2026-12-19 the nightly
  (`differential-random`) failed on eight, and on none of them did cig
  give a different answer.
  - **Windows compares its thousand in eight jobs of 125,** where it
    had four of 250: a part took 56 to 79 minutes and three ran into the
    80-minute limit, so their programs were never compared. A part is
    now expected at about 40. Linux and macOS keep four; the seeds, and a
    replay by seed, are what they were.
  - **A job no runner took is run again, at most twice.** GitHub cancels
    such a job after 15 minutes with no steps (13 macOS jobs on 7
    nights). A run cannot run its own jobs again, so a second workflow
    (`differential-random-rerun`) does it when the night's has ended:
    only a job cancelled with no steps, only in a run the schedule or a
    person started and that failed, twice a job at most. A job that ran,
    to a difference, a timeout or a build error, is never run again by
    it. The run's summary names each kind.
  - **A difference is filed on a night when a job was cancelled.** The
    job that files (`file`) was skipped whenever any part was cancelled,
    whatever the others came to (2026-12-16 and 2026-12-18). It reads
    the logs of its own attempt, so a part run again does not file an
    earlier attempt's difference twice, unless it did not pass on the
    attempt before, when it reads every part's newest log so that no
    difference goes unfiled.

- **The plan's figures are fit again to the VM as it is, and `maps` is
  level with its bytecode** (#117). The VM counts two `steps` in a row
  (a loop's first statement makes such a pair every turn) in one
  instruction, in a function without a body. The plan weighed two, and
  its figures for a call of the runtime were those of a slower
  interpreter. Four things moved together:
  - **A function is weighed as the VM will run it.** First with each
    pair one instruction: if nothing of it comes out native, it has no
    body. If anything does, it keeps a body, the VM reads it one
    instruction at a time, and it is weighed again that way.
  - **`turns` 10 to 20, `quick` 5 to 12, `quick_call` 20 to 25.** The
    kit measures `quick` at 18 and the two kinds of `quick_call` at 17
    and 30, as it did on 2026-12-03 (nothing moved on the new pin).
    `quick` sits under its measurement because one `quick_call` stands
    for both kinds; `turns` stops at 25 because past it `spectral`'s
    outer loops go native around a loop of calls and the program runs
    1.262 of its bytecode's instructions.
  - **Measured** in machine instructions, least of 7, a stage `c`
    program over its stage `b` program: `maps` 1.016 before, 1.000 now
    (175,583,400 to 172,922,687; its lookup loop is left to the VM and
    the program has no native code). The other 20 compute programs are
    byte for byte the programs they were: none is over 1.000 but
    `richards` (1.021, and 1.015 of itself with `CIG_NATIVE=0`), which
    no trial set moved, and `spectral` (1.005, 1.005).
  - **Small loops of inline forms keep their machine code,** which the
    pair weighed once had taken from them on the old figures: `addany`
    0.399 of its bytecode, `float` 0.532, `sumidx` 0.350, `countto`
    0.293, the programs they were.
  - **Beyond the 21,** four of 168 corpus programs build differently:
    `maps`, cigo's own script (15 native bodies to 14; `help` in 0.999
    of the instructions it took), its test script (no native code now)
    and one typed-corpus script (0.2% more instructions).
  - `docs/research/data/plan-costs/` has the measurements of both
    dates, the 254 trial sets and the seven loops that decide them.
  - **Still open in #117:** a function that mixes such a loop with a
    native one (`maps` with one small arithmetic loop added is 1.016),
    which is the runtime's; a loop held in a stretch is weighed as if
    the VM ran it, which is what bounds `turns`; and the fit is on
    instructions, with no paper run since.

- **Decision 0010: guesses in the generator** (otmof-ops/cig-script#279,
  decision (d); [the record](docs/decisions/0010-guesses-in-the-generator.md)),
  the generator's half of how `cig-cherry` will compile from what a script
  was seen to do. An operand guess only where a site saw one tag, its
  miss sent to the runtime's `again`; a value held in a machine register
  on a guess only under the same cap, never in a function with a `try`
  or a burn, leaving at a landing or just after the instruction that
  failed its guard and writing back only what it holds; the first pc of
  every loop a resume point in a body that holds a guess; the profile
  handed to `cig-cherry` on standard input after the module, and with no
  profile the bodies byte for byte what they were. The runtime's half is
  otmof-ops/cig-script's decision 0008.

- **The pinned cig moves to cig-script `d6c524f`, and the code generator
  takes the native layout from `cig-native`'s constants** (#132).
  - **The offsets written into native code are the 64-bit layout on
    every host.** `cig-codegen` took the context's and the helper
    table's offsets with `offset_of!` from its own build. On a 32-bit
    host that is another layout, so a `cigcompile` built for armv7 would
    have made code that reads its context at the wrong offsets, with no
    error: the context is 64 bytes there and each helper slot four, and
    11 of the 16 offsets in `body.rs` would have been wrong. They are
    now `cig_native::layout`'s numbers, each asserted against the 64-bit
    layout in every build; a test fails where the generator takes an
    offset, a size or an alignment of a `cig-native` type from its own
    build; and CI compile-checks `cigcompile` for armv7, the one release
    target no job built, where an offset taken from the build fails.
  - **What the new pin brings:** the profile's bytes
    (`cig_native::profile`) and `cig __feedback --profile`, which the
    guesses of slice 3 read (decision 0010's first two boxes are
    ticked); the layout as constants; the VM's fourth machine
    (otmof-ops/cig-script#315); a start that builds the standard
    library's names once and reads the allocator's options at a cost
    the environment's size does not move (otmof-ops/cig-script#306); the
    padding check by words (otmof-ops/cig-script#316); and `cig-native`
    compiling for 32-bit targets again (otmof-ops/cig-script#319).
  - On the new pin: 4,376 rows the same and none different (1,941 on
    the scripts, 2,435 on the 100 random and the 100 typed programs);
    190 scripts warmed, 188 loaded, 76 ran native steps, 143 ran a
    typed entry.

- **The pinned cig moves to cig-script `86baabd`: a warmed script gets
  its typed entries** (otmof-ops/cig-script#279). `cig cherry warm` now
  asks `cig-cherry entries` first and keeps the typed entries it gives,
  and `cig run` calls them. `fib` warmed executes 0.071 of its cold run's
  instructions, where it executed what it did cold.
  - **The differential suite learns the warmed run's new line,** which
    now also says how many typed entries the kept code holds and whether
    a call loaded their code (`entries=`, `unit=`). A run that made no
    call a typed entry could take, as a run stopped by a step budget of
    one or two has not, passes with `loaded=no`; a run that refused
    anything, or loaded nothing where there were loops, fails.
  - **A third floor:** the suite's own scripts that ran a typed entry
    (38 of the 46 warmed). The two others are set again by
    the same rule: more scripts are warmed now, and fewer count steps in
    a loop's body, because a function with a typed entry and a loop is
    called through the entry, which runs its loop natively too.
  - **No warmed script falls back to its loops alone:** `warm` runs with
    `--verbose`, and a script whose typed entries were not kept fails the
    suite with the line that says why. That would mean this compiler
    lowers a script to another module than cig keeps for it.
  - On the new pin: 4,381 rows the same and none different; 192
    scripts warmed, 190 loaded, 75 ran steps in a loop's body,
    143 ran a typed entry. With the warmed runs told to load nothing,
    every row passes and all three floors fail.
  - Decision 0009's last box is ticked.

- **`cig-cherry entries`: a script's typed entries and bodies from its
  text** (otmof-ops/cig-script#279). The compiler `cig cherry warm`
  starts has a second command. `entries` reads a script's text on
  standard input, lowers it as `cig run` does (the same check, the file
  name `""`, the default level), and writes the section a stage `c`
  program carries for it: the typed entries, their sites, and the
  bodies. The footer names the module the lowering made, so a cig takes
  the answer only when that is the module it keeps for the script.
  - **What it is for.** `fib` warmed executes what it executes cold,
    and its stage `c` program 0.069 of that, because its gain is a
    typed entry: a function compiled whole for its argument types, from
    the lowering's intermediate form, which a kept module does not
    carry. A cig that asks `entries` can keep that entry.
  - **One function makes a program's section and this answer:**
    `cig_codegen::script_section`, which `cigcompile build --stage c`
    now calls. Thirty programs (five scripts, each with
    `CIGCOMPILE_BODIES` unset and at its five values) build to the
    bytes they built to before.
  - **A cig that does not ask is unchanged.** `bodies` and `--versions`
    answer byte for byte as before, and a `cig-cherry` from before this
    answers `entries` with status 2, which is how a cig tells an older
    compiler and asks for bodies.
  - Statuses are `bodies`' own: 3 for a script that is not UTF-8, does
    not parse, does not check, or holds something the lowering does not
    take; 4 for a defect. Decision 0009's point 7 is rewritten for it.

- **cig-cherry's first version, measured beside the compiled programs**
  (otmof-ops/cig-script#279). On one runtime, over the 13 compute
  programs that have loops to compile, a stage `c` program executes
  0.99 of a warmed `cig run`'s instructions: the bodies are the same,
  and the 1% is the compiled program's shorter start. `fib` is the
  exception at 0.069, its gain being a typed entry, which `cig cherry
  warm` does not make yet. `richards`, `maps` and `spectral` are slower
  with native code than without, warmed and compiled alike (1.024,
  1.015, 1.005 of their instructions), which is #117. Decision 0009 has
  the table's summary, the wall times and how they were taken, and its
  last box is ticked.

- **The pinned cig moves to cig-script `4e42ddc`**, the commit that has
  `cig cherry warm` and the native cache it fills
  (otmof-ops/cig-script#308).
  - **Nothing here had to change for it.** The bytecode (format 2), the
    lowering (version 1), the `native` section (version 2, interface
    2) and the appended program's format are what they were, and cig
    is still 1.25.0. A `cig-cherry` built here and a `cig` built there
    agree on every field `cig cherry warm` compares.
  - **What a program gets from it.** cig's own allocator wrapper
    (otmof-ops/cig-script#307): the runtime asks mimalloc the ordinary
    way for ordinary alignments, which took 3.39% of the instructions
    off 27 programs under `cig run` (`trees` 9.3%) with none heavier.
    A program built from here on runs on that runtime.
  - **What the suite gets from it.** A reference `cig` that can warm a
    script, which the differential suite's warmed way needs.
  - The `mimalloc` crate leaves both lock files and the notices with
    it; `libmimalloc-sys`, which it wrapped, stays.

- **`cig-cherry`, a second executable: a bytecode module's bodies,
  compiled.** `cig cherry warm` starts it. cig links no code
  generator, so the generator stage `c` uses is given a command line
  of its own: a module on standard input, a stage `c` section of its
  bodies on standard output. How it runs, and why it is an
  executable of its own, is
  [decision 0009](docs/decisions/0009-how-cig-cherry-runs.md).
  - **`cig-cherry bodies --arch <x86-64|aarch64> [--rule <loops|every>]
    [--report]`** writes the body of every function the rule gives
    one, with the module's hash and the rule in the section's footer,
    and nothing at all when no function gets one. A body is byte for
    byte the one `cigcompile build --stage c` makes of the same
    module. `--report` adds a line a function to standard error.
  - **`cig-cherry --versions`** prints nine lines, a name and a value
    each: the package, the cig it was built against, the lowering and
    its level, the bytecode format, the section's version and
    interface, the generator (this package's version, `cig-codegen`'s
    and Cranelift's, in one word) and the machines it compiles for.
  - **What it reads.** Standard input and its arguments, and nothing
    else: no file, no environment variable (`CIGCOMPILE_BODIES` is
    `cigcompile build`'s), no clock. The module is parsed and verified
    before the generator sees it.
  - **Exit status.** `0` done, `2` usage, `3` the module was not
    accepted, `4` the generator failed on it, `1` standard input or
    standard output failed. Nothing is on standard output unless the
    status is `0`.
  - **Bodies are this version's scope.** An entry, a function compiled
    whole for its argument types, needs the script and is made by
    `cigcompile build --stage c` alone.
  - **In the library:** `cig_codegen::body_section` (a verified
    module, its hash, a rule and a machine in; the section's bytes and
    the report out), `cig_codegen::generator` and
    `cig_codegen::VERSION`. `cigcompile build` is unchanged.

- **The differential suite runs every script warmed** (`DIFF_WARMED`),
  where native code loads (Linux on x86-64 and aarch64): `cig cherry
  warm`, then `cig run`. It is how the code `cig-cherry` makes is held
  to the tree-walker under `cig run`, as a stage `c` program's is.
  - **What is compared.** `cig cherry warm` runs once for a case, in a
    home laid out for it and with this build's `cig-cherry` first on
    its `PATH`. Every run of the case is then `cig run` on its default
    engine in that home, put back as `warm` left it before each run,
    and compared with the same run on the tree-walker: output, errors
    and exit status in every mode, the files, the journals, the engine
    each record names, and the step-budget sweep. The rows are named
    `warmed`. The warnings of a script's check are compared too: a
    warmed run says them on every start, as `cig run` does.
  - **That native code ran.** A warmed run that loaded nothing runs
    its bytecode and passes every one of those rows. Each warmed run
    names a file to cig (`CIG_INTERNAL_NATIVE_STATS`), and one more
    row a script reads it: `warmed_runs_really_ran_native_code` (every
    run of a script `warm` warmed loaded its native code) or
    `a_script_with_nothing_to_warm_runs_as_before` (no run found any).
    The scripts whose first run loaded native code, and those whose
    first run counted steps in it, are held to two floors in
    `tests/differential.toml`, counted over the scripts the suite
    carries; the suite's last lines print the counts.
  - **The switch.** Unset, the way runs where native code loads;
    `DIFF_WARMED=0` leaves it out; `only` runs it alone; `off-native`
    gives the warmed runs `CIG_NATIVE=0`, which passes every row and
    must fail both floors.
  - **Before anything is compared** the suite warms a script of its
    own and reads its stats line, so a cig without `cig cherry` or a
    `cig-cherry` that is not found stops the run with one message.

- **The pinned cig moves to cig-script `5db25fa`**, the commit of
  cig-script's main that cig-cherry's first build is made against.
  - **Nothing here had to change for it.** The bytecode (format 2), the
    lowering (version 1), the `native` section (version 2, interface
    2), the layout of a value in a frame and the appended program's
    format are what they were at `da5cd6f`, and cig is still 1.25.0.
    The code generator and the compiler build against the new commit
    as they stand.
  - **What a program gets from it.** A program runs on the runtime it
    was built with, so this reaches programs built from here on: the
    VM's general path charges a step with a compare and a subtraction,
    as its fast loops do (otmof-ops/cig-script#301). It is what runs a
    function whose registers carry cells, in a stage `b` program and
    in everything of a stage `c` program that has no machine code.
  - **What is in the runtime and not used by a program.** `cig-native`
    names all eleven tags of a value and has a set of tags in sixteen
    bits, `tagset::TagSet` (otmof-ops/cig-script#291); the VM can
    record what a function's sites saw, and `cig __feedback` prints it
    (otmof-ops/cig-script#296, otmof-ops/cig-script#298). A compiled
    program records nothing, whatever its environment asks for.

- **The plan no longer weighs what the interpreter does not run** (#117).
  After an instruction that reads or writes a list's element the
  bytecode carries one or two `nop`s. The VM goes past them without
  running them and machine code emits nothing for them, but the plan
  counted each as an instruction of its loop: work the interpreter did
  and machine code saved. They are out of a loop's count, so a loop of
  dictionary lookups and strings, which gained nothing from machine
  code, is left to the VM.
  - **Measured** in machine instructions, a stage `c` program over its
    stage `b` program: `words` 1.013 before, 0.970 now; `maps` 1.036
    before, 1.015 now. The other 19 compute programs are byte for byte
    the programs they were. cigo's own script goes from 22 native
    bodies to 15 and runs `help` in 0.985 of the instructions it took.
  - **The plan's figures, measured one by one for the first time**
    (`docs/research/data/plan-costs/`): a base loop and one statement
    more, counted as machine code and with native code off. Until now
    the figures had only been fit, by sweeps over whole programs.
  - **A tie leaves a loop to the VM, and the code now says so.** Level
    does not pay for a body.
  - **Still open in #117:** `maps` is 1.5% over its bytecode, not level.
    The second of two step counts in a row is still weighed where the
    VM runs the pair as one instruction; taking it off alone would
    leave small arithmetic loops as bytecode that run 2.5 times faster
    as machine code, so it waits for the figures it depends on
    (`turns`, `quick`) to be measured again together.

- **The differential suite compares its cases side by side, and a pull
  request no longer waits an hour for it.** `DIFF_JOBS=<n>` is how many
  cases are compared at once: unset, one for each core; `1`, one after
  another, as before.
  - **The log is the same at any number.** A case's rows stay together
    and cases print in the order the suite lists them, so two runs
    differ only in the seconds of the last line. The suite checks that
    ordering on itself before it compares anything, and CI runs
    CigScript's examples at one case and at four and holds the two logs
    to each other. `examples/shell-out.cig`, which gives a program of
    the machine's own five seconds, runs with nothing beside it.
  - **No tick between commands.** The suite waited for each command on
    a 5 ms poll and lost 2.8 ms on each of the 46,833 it starts for
    1,887 rows. It now returns when the command's output ends.
  - **Measured,** the whole suite with 25 random and 25 typed programs
    on a development machine: 672 s one case at a time before; 514 s
    with the wait fixed; 248 s at four cases; about 150 s at sixteen.
    The rows are the same 1,887 every time.
  - **A command stopped at its 180 second limit is a difference.** Two
    commands stopped the same way compared equal before; a stopped
    command now matches nothing, and the run fails.
  - **CI.** A pull request's verdict took 58 to 93 minutes, most of it
    five jobs that each ran the suite one case at a time for 29 to 40.
    The `test` job's work is now jobs side by side: the lints, the
    tests and the suite on the scripts in one leg, the suite on the 200
    generated programs in another, and one clean release build a system
    for the hashes (#9) and the budgets (#14). The two legs' rows are
    the one suite's, 1,457 and 1,692 of 3,149, the same row for row.
    Every job has a time limit.
  - **The night's thousand programs a system are four jobs of 250,**
    from the same seeds (#119): one job compared them for 3 to 5.7
    hours, within 18 minutes of the six a job may run on Windows.

- **The nightly generated programs file what they find.** The job that
  opens an issue for a difference (`differential-random`) could not open
  one in two cases. A listing over 150 lines ended its step before the
  issue was written. And a difference among the typed programs, the ones
  whose arithmetic runs as native code at stage `c`, was never looked
  for: the step searched for other words than the suite prints. It files
  both now, and names `DIFF_TYPED_RANDOM` for replaying a typed one.
  - **A machine that cannot write is not a difference.** One night a
    hosted runner's disk gave input/output errors for 223 programs in a
    row; each build that could not write its program was reported as
    differing from `cig run` and shrunk, most of them to nothing. The
    suite now lists such a program as not compared, compares the rest,
    and ends with a status of its own (2; a difference is 1). Before it
    compares anything it checks, on every system, that it still knows
    the compiler's words for a build that cannot write.
  - **What the runs have found.** In 24 nights since 2026-11-08, no
    difference between a program and `cig run`: the two red nights were
    that disk and a runner that never came back.

- **Measured again on 2026-11-26**, both built from `main` (this
  compiler at `6882f02`, cig at otmof-ops/cig-script `ca5236b`), whole
  processes, every side in the same rounds, fifteen hours after the run
  before ([the
  paper](https://github.com/otmof-ops/cig-script/blob/main/docs/BENCHMARKS-2026-11-26.md)):
  a stage `c` program takes 0.94 times Lua 5.4's time over the compute
  programs both have (0.98 in the run before) and 0.45 of CPython 3.12's
  (0.48); a stage `b` program takes 1.31 times Lua's time (1.36).
  `mandel` takes 0.18 of its stage `b` time (0.24), chiefly for a loop's
  scratch registers being freed once. The 21 compute programs take 0.76
  of their stage `b` time: faster on 9, level on 9, slower on 3. **Three
  come out slower with their native code than as bytecode:** `maps`
  1.04, `strings` 1.03 and `words` 1.05, where in the run before they
  were level (0.99, 0.97, 0.99). Timed alone, `maps` and `words` are
  1.05 and 1.05 and `strings` is at the 3% line. Their loops are strings
  and dictionary lookups, which the runtime does for the native code one
  call at a time, and the plan's figures were measured before the VM's
  fast loop changed; what moved the three is not separated yet (#117).

- **The pinned cig moves to cig-script `da5cd6f`**, and the tests name
  the tree-walker.
  - **What a program gets from it.** A program runs on the runtime it
    was built with, so these reach programs built from here on: a
    function's native code is given up on its own steps, not the run's
    (otmof-ops/cig-script#283); six bulk built-ins, `xs.repeat(n)`,
    `xs.counts()`, `m.inc(key)`, `xs.count(x)`, `s.count(sub)` and
    `xs.extend(ys)` (#284); a step counted by one subtraction and a
    branch, with a step budget or without, and `for x in xs` in the
    VM's fast loop, which is what runs a stage `b` program and
    everything of a stage `c` program that has no machine code (#286).
  - **The reference is named.** `cig run` now picks its engine by
    itself (`auto`: the VM when a module is kept for the script, the
    tree-walker when none is, with the module made for the next run
    by a process left behind, #285). The differential suite's
    reference is the tree-walker, so every harness here that runs the
    interpreter says so (`CIG_ENGINE=tree`): the tests, `cigcompile
    bench`'s interpreted side, `bench/bench.toml` and
    `ci/nothing-installed.sh`. A compiled program is unchanged by the
    setting: it never chooses an engine.

- **Stage `c`: a loop's scratch registers are freed once, where the
  loop is entered** ([decision 0008](docs/decisions/0008-native-code-on-the-vms-frame.md),
  "A loop's scratch registers").
  - **What it was.** Machine code may store a number over a register
    only when what was there owns no memory, so every inline write
    tested the register's old value first, with a call of the runtime
    beside the test for the case that it did. In a loop of arithmetic
    that is a test at every write of every turn. The call is never
    made there, and it still kept every float the loop holds out of
    the machine's registers, which a call does not preserve.
  - **What it is.** For each loop the compiler finds the registers
    that own no memory anywhere in it: those nobody reads again where
    the loop starts, and that every instruction of the loop that
    writes them can only leave a number, a bool or null in. `a - b` is
    a number or an error; `a + b` is a string when both are, so it
    counts only when one side is known to be none. They are freed
    once, by the runtime, where the loop is entered from outside, and
    written with a plain store from then on.
  - **Entered elsewhere.** A body entered inside such a loop, and one
    the interpreter comes back into from a run that began outside it,
    makes the same registers ready before it goes on. The checked
    build tests every such write instead of trusting it.
  - **Measured**, cycles of whole processes pinned to one core,
    against this compiler before, on one runtime: `mandel` takes 0.66,
    `loop` 0.90, `fannkuch` and `richards` 0.98, the 21 programs
    0.976. In machine instructions `mandel` runs 0.71 and `loop` 0.79,
    and no program more.
  - **It also takes back what the list forms cost.** Since `for x in
    xs` landed, a loop of arithmetic carried that call: `mandel` ran
    6.7% more instructions than before it, and `loop` 2.9% more.

- **A stage `c` program calls its bytecode functions at the speed of a
  stage `b` one** (cig's runtime, the commit pinned here). A program
  whose top level is native and whose functions are bytecode paid
  about 63 machine instructions at every call between those functions:
  the runtime asked the native code's tables about each function that
  came on top. `spectral` took 1.06 of its stage `b` program's time in
  a benchmark run for it. The runtime now keeps the answer on each
  function, and a stage `b` program's calls are cheaper for it too
  (`fib` runs 0.94 of its instructions, `trees` 0.96). Nothing in
  cigcompile changes but the pin; `spectral` at stage `c` runs 0.7%
  more instructions than at stage `b`, where it ran 5.6% more.
  - **Measured** on 2026-11-25, both built from `main`, whole
    processes, every side in the same rounds
    ([the paper](https://github.com/otmof-ops/cig-script/blob/main/docs/BENCHMARKS-2026-11-25.md)):
    a stage `c` program takes 0.98 times Lua 5.4's time over the
    compute programs both have (1.37 a day earlier) and 0.48 of
    CPython 3.12's (0.66). `nbody` takes 0.56 of its stage `b` time
    (1.00), `sieve` 0.53 (0.78), and the 21 compute programs
    0.76: faster on 9, level on 11, slower on 1
    (`json-deep`, which has no native code: its two programs are the
    same file). The stage `b`
    program they are held to is itself faster: 1.36 times Lua's
    time, where it took 1.83.

- **Stage `c`: a record's fields are read where they lie, and the
  runtime runs one instruction at a time for what machine code does
  not** ([decision 0008](docs/decisions/0008-native-code-on-the-vms-frame.md),
  "A map's field, and the runtime for one instruction"; #32, #35).
  - **`b.vx` and `b.vx = v` are native** where the field holds a
    number. cig's runtime gives every map a script writes as a record
    a shape (a number shared by the maps with the same keys in the
    same order) and keeps, for each field instruction, the shape it
    last found its field in and the field's place. Machine code
    compares one number and reads the value at that place.
  - **What an inline form does not cover is no failed guess any
    more.** Its fall back asks the runtime to run that one instruction
    where the frame stands (`quick`): a string where a number was
    guessed, a value that owns memory, a map of another shape. Only
    what the runtime does not run that way is the interpreter's, and
    counted.
  - **An instruction with no machine code is one such call** where the
    runtime has it: an upvalue, a string, a list or a map made, a
    builtin that calls no function of the script. A loop no longer
    needs a stretch of the interpreter for one of them.
  - **`for x in xs` is native whatever the items are:** one that owns
    memory is put in its register by the runtime.
  - **`math.sqrt` is a machine instruction.**
  - **The plan's figures were fit again.** cig's interpreter runs the
    compute programs in 0.85 of the time it took, so an instruction in
    it now counts 15 where it counted 21, and a loop is taken to make
    ten turns. With the old figures `trees` got native code that ran
    slower than its bytecode.
  - **First readings**, this machine, against the stage `b` program on
    the runtime before this work: `nbody` takes 0.43 (it took 1.01),
    `richards` 0.65 (0.94), and the 21 programs together 0.585 (0.667).
    The bytecode itself now takes 0.85, and no program is slower
    compiled than as bytecode by more than the measurement's noise.
  - **Needs** cig's source at the commit this compiler now pins (in no
    release yet): cig-native's table has nine functions.

- **Stage `c`: `for x in xs`, `xs.push(v)`, and values that own memory
  moved without a failed guess**
  ([decision 0008](docs/decisions/0008-native-code-on-the-vms-frame.md),
  "What owns memory is asked for"; #32, #34).
  - **A loop over a list is native** where its items are numbers,
    bools or null: the list is read where it lies, as `xs[i]` reads
    it. A loop whose items are strings or maps (it reads a field of
    them, or calls a method on them) stays the interpreter's.
  - **`xs.push(v)` is native,** through a function of cig's runtime.
  - **A string, a list or a map in the way no longer costs a loop its
    native code.** Machine code cannot share or free such a value, so
    a `mov` of one, or a number stored over one, used to be handed to
    the interpreter and counted as a failed guess, and a body whose
    guesses keep failing is given up. It now asks the runtime for the
    move (`copy`) or for the register to be freed (`clear`), which is
    no guess.
  - **First readings**, this machine: `sieve` takes 0.39 of its stage
    `b` time (it took 0.71), and `fannkuch` holds its 0.23 under every
    set of figures tried, where one `mov` of a list could send it back
    to bytecode.
  - **Needs** cig's source at the commit this compiler now pins (in no
    release yet): cig-native's table has six functions.

- **Stage `c`: a call no longer ends native code, and a function's own
  code can be native**
  ([decision 0008](docs/decisions/0008-native-code-on-the-vms-frame.md),
  "A call from a body, and a function's own code"; #32, #34).
  - **A call is carried.** A loop that called a function stayed
    bytecode whole: the native code had to return at the call and be
    entered again after it, which cost more than the call. cig's
    runtime now makes the call and runs the callee to its return under
    the native code, so a loop with enough arithmetic around a call
    stays native around it. The compiler weighs both ways for each
    call.
  - **A function's straight code.** A function with no loop got no
    native code of its own unless every value in it was a number of a
    known type. Now a function's code outside its loops is weighed as
    its loops are, and compiled when there is enough arithmetic in it
    to pay for entering it: a helper a hot loop calls. The top level
    runs once, and only its loops are weighed.
  - **`/` on two ints is native:** an int when it divides exactly, the
    two as floats otherwise, as the interpreter has it.
  - **What a program does is unchanged.** The differential suite's two
    test builds of each script now make its calls both ways: one
    carries every call, the other (the one that checks every proven
    type) leaves every call to the VM's own loop.
  - **First readings**, this machine, whole processes pinned to one
    core: `spectral` takes 0.79 of its stage `b` time (it was level),
    and no other program of the set moved by more than 3%. cig's own
    calls got cheaper at every stage on the way (`fib` at stage `b`
    takes 0.89 of the time it took).
  - **What a build says.** A script none of whose functions got native
    code reads `... and none of its functions has native code of its
    own (...)`; `--json`'s `weighed` counts every function the
    compiler weighed and left, not only those with a loop.
  - **Needs** cig's source at the commit this compiler now pins (in no
    release yet).

- **Stage `c`: native code for loops, on the VM's own frame**
  ([decision 0008](docs/decisions/0008-native-code-on-the-vms-frame.md);
  #32, #34). `cigcompile build --stage c` now compiles a loop whose work
  is arithmetic wherever it stands, the script's top level included, and
  not only whole functions on numbers. The machine code (a **body**) runs
  on the frame cig's VM made for the function, so it can sit beside
  anything: an instruction it has no machine code for (a string, a list,
  a map, a builtin, a `try`, a `burn`) the interpreter runs on the same
  frame, and the bytecode goes on wherever the body stops.
  - **What a program does is unchanged.** Every error is the
    interpreter's, the step budget stops on the same step, and
    `CIG_NATIVE=0` runs the bytecode alone. The differential suite holds
    every script to `cig run` at stage `c`, and again as two test builds
    with a body for every function (`DIFF_BODIES`, on every pull request
    and nightly), one of which compares each type the compiler proved
    with the register's real value at every instruction that uses it.
  - **Types for speed (stage D's first step).** A type pass over the
    bytecode proves each register's type at each instruction; inside a
    body a register proven an int, a float or a bool is kept in a machine
    register, and no tag is read or written. The checked test build
    found the pass wrong on its first full run, in 3 of 100 random
    programs: after a range written as a value (`str((0..n))`) it took a
    register for an int that an empty range leaves untouched. Fixed, and
    kept as a program of the typed corpus.
  - **Only where it pays.** Native code saves about two nanoseconds an
    instruction and going between it and the interpreter costs several
    times that, so each loop is weighed and compiled only when it comes
    out ahead; a loop that reads a list or calls a function each turn
    stays bytecode. By the compiler's figures a stage `c` program is
    never slower than its stage `b` program, and the runtime bounds what
    a wrong guess can cost.
  - **Lists of numbers.** A body reads and writes a list's elements
    where they lie (`xs[i]`, `xs[i] = v`, by an int, for numbers, bools
    and null): it asks the runtime once where they are and keeps that
    in view until it next hands an instruction to the interpreter.
    Anything else in the list's place, or in the list, is the
    interpreter's.
  - **Measured** on 2026-11-24, both built from `main`, whole
    processes pinned to one core, every number computed twice
    ([the paper](https://github.com/otmof-ops/cig-script/blob/main/docs/BENCHMARKS-2026-11-24.md)):
    where a program has native code it takes 0.52 of its stage `b` time
    (`mandel` 0.18, `fib` 0.26, `fannkuch` 0.30, `loop` 0.50, `sieve`
    0.78), and 0.78 over all 21 compute programs: faster on 7, level on
    14, slower on none. A stage `c` program takes 0.66 of CPython
    3.12's time over those programs and 1.37 times Lua 5.4's.
  - **What a build says.** `native the top level and 2 functions
    compiled, 1 left to the bytecode`; a script with no loop that pays
    and no function on numbers is the stage `b` program, with a note
    that says which (`none of its loops would run faster as native
    code, ...`). `--json`'s `native` gains `top`, `bodies`, `typed`,
    `weighed` and `bytes`. `cigcompile verify` holds a body to a fresh
    compile by the rule the program records.
  - **Needs** cig's source at the commit this compiler now pins (in no
    release of cig yet): `cig-native` interface 2.

- **Stage `c`: native code for functions on numbers** (#32, #34).
  `cigcompile build --stage c` compiles the functions whose every value
  is an int, a float, a bool or null to machine code, ahead of time, and
  puts it in the program beside the bytecode (a `native` section). cig's
  VM calls it where a call's arguments are of the types it was compiled
  for, and runs the bytecode everywhere else. The program does the same
  thing either way: every error is made by the interpreter's own
  operators, from the operands native code left with, and the step
  budget stops it at the same step.
  - **Where.** Programs for Linux on x86-64 and aarch64, on a runtime
    that runs stage `c`: cig's source at the commit this compiler now
    pins, in no release of cig yet. Elsewhere, and for a script with
    nothing to compile, `--stage c` makes the stage `b` program and says
    why in a note. A build says how many functions it compiled;
    `--json` gives the reason for each one left (`native`) and carries
    the notes it does not print (`warnings`).
  - **What.** A function that works on numbers and bools with `if`,
    `while`, `for i in a..b` and calls of other such functions. Not yet:
    a script's top level, strings, lists, maps, closures, a variable
    another function shares, builtins, `try`, `burn`, and an int divided
    by an int. Each of those stays bytecode.
  - **Held to the tree-walker.** The differential suite builds every
    program at stage `c` as well (1,561 comparisons with the typed
    corpus and 200 random programs, none differing), 100 typed random
    programs ride each pull request and a thousand run nightly.
  - **Held to the script.** Machine code cannot be read as a script
    can, so `cigcompile verify` compiles the script again and holds the
    program's native code to it, byte for byte: the same input gives the
    same bytes on every system. `CIG_NATIVE=0` runs a program on its
    bytecode alone.
  - **How fast.** Three programs made of such functions took 0.045 to
    0.128 of stage `b`'s time, 0.15 to 0.35 of Lua 5.4's and 0.59 to
    1.78 of LuaJIT's
    ([first numbers](docs/BENCHMARKS-2026-11-23-stage-c.md)). Of the
    benchmark set only `fib` has such a function, so the set's numbers
    do not move yet.
  - **The code generator** is a crate of this repository,
    `crates/cig-codegen`, on Cranelift 0.137.3 (pinned exactly). It is
    linked into cigcompile alone: a program carries none of it. Building
    cigcompile now needs Rust 1.97.
- **The differential suite corners arithmetic.** 36 programs under
  `tests/corpus/typed/` keep their arithmetic inside functions that take
  and return only ints, floats, bools and null (what stage `c` compiles
  to native code): overflow at both ends of `i64`, modulo by zero and by
  -1, a NaN in an ordering and as a condition, an int beside the float
  it rounds to, the call depth at the limit and one past it, a range
  wider than the limit, the step budget spent inside a function and
  inside a nested call, each error caught and uncaught. A typed random
  mode (`DIFF_TYPED_RANDOM=<seed>:<count>`) makes more of them. Stage
  `a` and stage `b` agree with the tree-walker on every one.
- **Stages C and D are designed.** Three decision records say how they
  start: typed specializations compiled ahead of time and entered from
  the VM (`docs/decisions/0005`), native code as a section of the program
  that the program maps from its own file, with every error still made by
  the interpreter's own operators and the step budget exact (`0006`), and
  which crate holds the inference, the generator and the loader (`0007`).
- **The compiler study is in the repository** (#98): `docs/research/` holds
  17 studies of other compilers read from pinned source (308 mechanisms,
  each with a proposed take, adapt or reject for cig), indexes by issue
  and by decision, a census of what cig 1.25.0's VM executes, and what
  the released runtime's code is made of.

## 0.5.1 — 2026-11-23

Programs for cig 1.25.0, and two defects of stage `b` fixed. In a program
built at stage `b` by 0.5.0, a function given a second name after it was
called could fail with `cannot call null` or call the wrong function
without an error, and a function that ran before a declaration it read
printed `null` or wrote the wrong variable. **Build again any stage `b`
program 0.5.0 built from a script that does either.** The first is fixed;
a script of the second kind is refused at stage `b` (E1010) and builds at
stage `a`, as before. Stage `a` programs never had either.

Both were in the lowering, which is cig's now: cigcompile calls
`cigscript::lower` and carries no copy, so a stage `b` program and `cig
run --engine vm` (new in cig 1.25.0) are lowered by one piece of code.
For the 25 benchmark programs, the language tour and the examples, at
`-O0` and `-O1`, the bytecode is what 0.5.0 emits, byte for byte.

- **cig 1.25.0.** `Cargo.toml` and `fuzz/Cargo.toml` pin `cigscript` at
  the tag `v1.25.0` (the compiler had been on the commit that brought the
  lowering, and the fuzz crate still on `v1.24.0`), `src/digests.rs` is
  `ci/digests.sh v1.25.0`, the bench nightly asks for 1.25.0's runtime, and
  the third-party notices are made again. The guides' transcripts are from
  this build: a hello is 17.0 MB on Linux x86_64 and 10.9 MB on Apple
  Silicon, since cig 1.25.0 is the larger runtime.

- **The memory gate holds a benchmark to what it holds of its own.**
  `bench --against` compared what a program touched: its peak with
  transparent huge pages off, the pages of files it had mapped included.
  For a small program nearly all of that is its own file, and how many of
  those pages the kernel maps follows how the file lies in the page cache,
  not what the program uses: one compiled hello, the same bytes, peaked at
  12.8 MB as `build` wrote it and at 6.0 MB written again 4 KiB at a time,
  with 0.5 MB of its own both times. On cig 1.25.0, whose code is 0.6 MB
  larger than 1.24.0's, every compiled program of the fast set read 1.5 to
  2.0 MB more and held nothing more, and the gate failed each row. `bench
  --json` now also gives `own_bytes` (the peak less the pages of files; the
  bench already read it for the budget of a compiled hello), and the gate
  holds a row to that where both sides have it, to what both touched where
  one does not, and to the resident set where one has neither. The table
  shows all three. What the gate gives up: a program that maps more of its
  files' pages no longer fails a row, so a runtime that grows shows in the
  size budget and in the table's `touched` column, not in this gate.

- **One lowering, cig's.** The lowering (source to CIR to bytecode:
  `src/cir`, `src/bc` and their tests, about 13,900 lines) is no longer
  here. cigcompile calls `cigscript::lower`, the copy `cig run --engine vm`
  uses (cig-script#254), so a program built at stage `b` and a script run
  on the VM are lowered by one piece of code and cannot drift.
  `--emit cir`, `--emit bc`, `--passes`, `--passes-diff` and `--remarks`
  work as before, through `src/emit.rs`. For the 25 benchmark programs,
  the language tour and the examples, at `-O0` and `-O1`, the bytecode is
  what 0.5.0 emits, byte for byte.

- **Fixed: a function given a second name after it is called** (from
  cig-script). In a program built at stage `b`, a `pull` that was called
  and then named again (`roll g = f`) had its calls read the new name's
  slot: `cannot call null` (E404), or, where the new name was assigned
  again, the wrong function called without an error. Stage `a` never had
  it. **A stage `b` program built by 0.5.0 from a script that does this
  should be built again.**

- **Stage `b` refuses a script that reads a name before its declaration
  has run** (from cig-script). The interpreter looks a name up as the
  script runs; a lowered function reads a slot, which printed `null` or
  wrote the wrong variable there. `cigcompile build --stage b` now refuses
  such a script and names the declaration (E1010); stage `a` builds it as
  before. `docs/LOWERING.md` in cig-script has the rule.

- **The differential suite checks more.** Each run's record names the
  engine that ran it, and the suite holds every side to the right one: the
  tree-walker for `cig run` and for a stage `a` program, the VM for a
  stage `b` program. It also runs cig's own `tests/walker` scripts (the
  ones written to fail, and the ones that read a name the hard way), which
  is where both defects above would have shown.

- **Benchmarks against other languages, and the references rewritten.**
  `docs/BENCHMARKS-2026-11-15.md` measures the programs cigcompile 0.5.0
  builds, at stage `a` and at stage `b`, beside `cig run` and the same 25
  programs in Lua, Python, JavaScript and Rust, every output checked; its
  raw data is `bench/results/2026-11-15/`, and the README has a new section,
  "How fast a program runs". Every number in both is made from the run's
  samples by CigScript's `bench/compare/report.py` and made again by its
  `check.py`, written apart from it. The references in `bench/ref/` are
  the rewritten set the run used, each the same program as its CigScript
  twin, statement for statement. `docs/commands.md` no longer says stage
  `b` is not yet faster than the tree-walker: it was faster on all 25
  programs measured.

## 0.5.0 — 2026-11-15

Programs for cig 1.24.0, and the first stage B programs. `cigcompile
build --stage b` makes a program that carries the bytecode its script
lowers to and runs it on cig's VM, held to the interpreter in output,
errors and every step budget; a build without `--stage` still makes
stage `a`. Every program is written in payload format 2, `--args
direct` makes a program that takes every argument as its own, and
`verify` reads a program part by part. The lowering from CIR to the
register bytecode is whole (`orchestrate.cig` lowers). `cigcompile
bench` reads a program's own peak memory, and its gate holds a
benchmark to the memory it touched.

- **Programs for cig 1.24.0.** The pinned runtime moves from cig
  1.21.0's release to cig 1.24.0's (cig-script's notes for 1.22.0,
  1.23.0 and 1.24.0 say what each gained: the bytecode VM, payload
  format 2 and a program's own flags first among them). The runtime a
  compiled program embeds is cig 1.24.0, so its `cigcompile verify`
  row prints `cig-v1.24.0-<target>`, and the pass, the SBOM and
  `cigcompile audit` name the same version. A program an older
  cigcompile built (format 1) still verifies, part by part as before.
- **A memory difference has to show in every round (#30).** The gate
  pooled a side's rounds into its highest memory reading and compared
  the two, so one reading could fail a row. It did on a pull request that
  changed version numbers and documents: `strings` interpreted read
  13.6 MB in each of `main`'s three rounds and 17.6 MB in one of the pull
  request's, the same pinned runtime (by sha256) running the same script
  on both sides. On the hosted runner that reading moves between those
  two values from run to run; on the test machine thirty runs stay within
  0.5 MB. `--against` now keeps each side's lowest and highest reading
  and holds the current side's lowest against the baseline's highest, for
  what a benchmark touched and for its resident set; the table shows
  those two figures and says so. One result file a side gives what it
  gave before. The cost: on a row whose reading moves like that, a real
  change smaller than the movement is not seen (`docs/BENCHMARKS.md`,
  "Memory, over the rounds").
- **The memory gate holds a benchmark to what it touched (#30).** A
  resident set is counted in the pages the kernel gave, and cig's runtime
  asks for 2 MiB pages past its heap's first 8 MiB: a block there is
  resident 2 MiB at a time from its first byte, so the figure moves by
  whole pages with where a program's blocks happen to land. Measured on
  the hosted runner: a compiled `strings` is resident 25.4 MB on cig
  1.21.0 and 29.3 MB on cig 1.24.0, and touches 18.3 and 17.7 MB; on one
  runtime the same script holds 13.7 MB of its own interpreted and 18.2
  MB compiled, and touches 6.8 and 6.6. A 10% limit on a 25 MB program
  was a limit of one such page. `bench` now takes one more untimed run
  of each side with transparent huge pages off for the program
  (`PR_SET_THP_DISABLE`, Linux) and reads its peak at its exit:
  `touched_bytes` in `--json`, beside `rss_bytes`. `--against` holds a
  row to what it touched where both sides have that figure, and to the
  resident set, as before, where one does not; its table shows both
  columns and says which is held to, and a failure names the figures.
  The limit is the same 10% and 1 MiB. The tables' `RSS MB` and the
  compiled hello's 14 MB budget are still the resident set
  (`docs/BENCHMARKS.md`, "How a benchmark is measured" and "The gates").
- **A benchmark's peak memory is read from the program's own address
  space (#30).** The `RSS MB` column and the budget "peak memory of a
  compiled hello, under 14 MB" took a child's peak from `wait4`. On Linux
  that is at least what the bench holds when it starts the program: a
  forked child has its parent's own memory resident until it execs, and
  the kernel keeps that mark across the `exec`. 0.4.1 let go of the
  runtime's bytes and set the mark back before `exec`, which removed the
  bench's earlier peak and not what it still held: on CI's tables, the
  runtime's size plus 3 MB. Every smaller program read that figure: a
  hello 19.3 MB on x86-64 and 16.8 MB on arm64, where its own peak is
  11.3 and 11.0 MB (a child of a process holding 96 MiB reads 102.7 MB by
  `wait4` and 1.4 MB of its own). The budget, held for the first time by
  the first cig after 1.21.0, could not be met by any program, and the
  memory gate could not see a change in a program under 19 MB. Now the
  untimed run that takes the peak is traced by the bench just long
  enough to read the program at its exit (`VmHWM` in its
  `/proc/<pid>/status`: the peak of the address space it got at its
  `exec`). The budget is the same budget, 14 MB, on that figure, and its
  row says the two parts: `11.3 MB (0.7 MB of its own, 10.7 MB of its
  files' pages)` on cig 1.23.0's runtime, `17.4 MB (6.6 MB of its own,
  10.8 MB of its files' pages)` on 1.21.0's. Where a process cannot be
  traced by its parent the column keeps `wait4`'s figure and the row
  reads "not measured" and is not held. The first run of the memory gate
  after this compares a `main` measured the old way with a pull request
  measured the new way, so it reads lower, never higher
  (`docs/BENCHMARKS.md`, "How a benchmark is measured" and "Compiled peak
  memory: the budget").
- **A call's window sits above every live register (#31,
  cig-script#230).** The VM now starts a callee's frame at its arguments,
  over every register above them, so the lowering places a `call`'s
  window above every register in use, gives a captured slot its register
  before any code, and moves a window taken early to the top when a value
  made since would outlive the call. No program executes a different
  number of instructions; cigo's module takes 0.3% more registers.
- **Stage B programs, payload format 2 (#31, #8, #40).** Every program
  is written in CigScript's payload format 2: a record, a `source`
  section, a section table and a 56-byte trailer. `--stage b` makes a
  stage `b` program, which carries the bytecode its script lowers to and
  runs it on cig's VM, and refuses a script that does not lower, verify
  and load with `E1010`, at the construct. A build without `--stage`
  makes stage `a`, as `--stage a` does, until stage `b` passes its speed
  gates. The
  record carries the stage, `-O`'s level (`opt`, default 1; `--passes`
  shapes `--emit` and `--remarks` only), the target triple, the
  runtime's sha256 and `own_flags`, which the script's
  `pack { own_flags: true }` or the new `build --args direct` sets: such
  a program takes every argument as its script's and no run flags.
  `verify` reads a format 2 program by part (`runtime`, `record`,
  `section table`, `section <id>`, `padding`, `trailer`), holds the
  `bytecode` section to a fresh lowering at the recorded level, and
  keeps format 1's parts for older programs. The `vm` feature is gone:
  the lowering and `--emit bc` are always built. The differential suite
  builds each script at both stages and holds both, and every step
  budget of a run, to `cig run`. Built against cig 1.24.0's library: a
  stage `a` program resolves its names there and runs within 1% of
  `cig run` (it ran up to 1.65 times its instructions), and a program
  that burns nothing makes no run record durable (seven `fsync`s to
  none: a compiled hello 14.6 to 1.8 ms with the home on a disk).
- **A loop's constants are made once (#31, cig-script#230).** A
  constant a loop needs in a register (`is[m] = false`, `2.0 * zr`,
  `> 4.0`, `k != 0`) is loaded once before the loop instead of on every
  turn; `and`, `or`, `??` and `?.` make both sides where their result
  goes instead of moving them there; a callee or receiver made by an
  expression (`fs[i](x)`, `xs[0].upper()`) is made in the call's
  window; a bool constant is an operand like a number (`x == true`).
  On cig's `bench/compute` the VM executes 14% fewer instructions on
  `mandel`, 8% fewer on `json`, 7% on `sieve`, 5% on `fannkuch` and 4%
  on `richards` (the median program, which has no such loop, is
  unchanged); output, errors (code, message, position) and every step
  budget stay the interpreter's.
- **An index is one bytecode instruction (#31, cig-script#230).** An index
  read is `getindex` and a plain indexed store `setindex`, each followed
  by `nop`s carrying the index's and the object's positions, where the
  VM now reports a wrong index type or a value that cannot be indexed;
  the type checks the lowering wrote around every index are gone (a
  compound store keeps them). An argument only its call reads is made
  in its place in the call's window instead of being moved there, and a
  value `-O1` forwards past its `stick` is made in the slot, so `-O1`
  never executes more than `-O0`. On cig's `bench/compute` the VM
  executes 10% fewer instructions at the median, and 45% to 68% fewer
  where programs index in their loops (`richards`, `fannkuch`,
  `deltablue`, `dispatch`, `trees`, `words`); output, errors (code,
  message, position) and every step budget stay the interpreter's.
- **The bytecode lowering writes tight code (#31, step 9).** A slot
  read needs no copy and a value stored into a slot is made in its
  register, where nothing can tell the difference; a constant operand
  is the instruction's (`addk` ... `lek`); a comparison that only
  decides an `if` or a loop is a fused compare-and-jump; a loop's end
  folds into the next statement's step mark; a call reads its closure
  straight into its window. Output, errors (code, message, position)
  and every step budget stay the interpreter's. The VM executes 25%
  fewer instructions at the median of cig's `bench/compute` (`loop`
  45% fewer).
- **The bytecode lowering, fifth part (#31).** A burn whose label is
  computed (`burn (s, name)`) lowers: the label is evaluated before the
  state map and the region reads it from its register each time the
  burn is entered, so a burn in a loop takes each turn's label, and a
  label that is not a string is the interpreter's error at the label.
  `orchestrate.cig` now lowers whole. A way out of a burn (`break`,
  `continue`, `snuff`, `cough`) leaves nothing after it that no run
  reaches, and an unlit burn no longer needs a frame of two registers.
  A top-level `chain` is declared as a top-level name and the top
  level's end returns its names, so `--light` answers as it does for
  the interpreter. The IR's burn now keeps its label's span. Only a
  `pack` root that runs a pull or a function is still refused.
  `tests/bc.rs` holds computed labels, `--light` and cigo's `--version`,
  `help` and `list` to the tree-walker.
- **Payload format 2 is decided (#31, #71, #8, #40).** One container
  holds a program's bytecode, its archives, its own flags and its
  provenance: a short record, a table of hashed sections and a 56-byte
  trailer, so a start hashes a constant amount whatever the script's
  size. The record, with the order the parts land in, is
  [docs/decisions/0004-payload-format-2.md](docs/decisions/0004-payload-format-2.md).
  No built program changes yet.
- **The bytecode lowering uses the IR's `key` and stored spans (#31).**
  A computed map key is checked where the interpreter checks it, before
  the entry's value, so a map with a computed key no longer needs to be
  refused when a later value can fail or run code. Index and store
  errors take their positions from the spans the IR stores, so a pass
  that replaces an operand no longer makes the lowering refuse it. A
  member store (`obj.k = v`) now stores its object's span too, and a
  store into something that is not a map is reported there.
- **The bytecode lowering, fourth part (#31).** Burns, their ops and
  compensations, `pack` and chains lower to the VM's burn instructions,
  so a whole script lowers: every generated program and every CigScript
  example and test script but one does. A burn is `burn.enter` with its
  region, `comp.enter` with its `unburn` block, `comp.leave` and
  `burn.leave`, left innermost first by `break` and `continue` across
  tries; an effect is `burn.op` with the VM's kind; a pull with an effect
  outside its own burns is `requires_burn`. `pack` roots and chain steps
  are checked as each is evaluated, as the interpreter checks them.
  Refused with their position: a burn whose label is not a string
  literal (`orchestrate.cig`'s `burn (s, name)`), and a `pack` root that
  runs a pull or a function. The IR's burn now keeps its `unburn`
  block's span. `tests/bc.rs` holds burns to the tree-walker on output,
  errors, steps, files, journal, plan and rollback, at every step budget.
- **The bytecode lowering, third part (#31).** `try`/`ashtray`/`finally`
  lower to the VM's handlers (`try.enter`, `try.leave`), with `break`,
  `continue` and `snuff` running every `finally` they leave; `cough` is
  `throw`; a builtin, a module or `args` used as a value (`roll f =
  len`) is `loadg`. Only burns, `pack` and chains are still refused.
  `tests/bc.rs` holds every way out of a `try` to the tree-walker,
  output, error, position and step count, at every step budget.
- **The bytecode lowering, second part (#31).** Closures that capture
  (cells, a fresh one per loop turn) and pulls that call themselves or
  each other by name; lists and maps with the interpreter's errors at
  its positions (an index's type at the index, a value that cannot be
  indexed at the object); `for` over ranges, lists, maps and text;
  interpolation, `exhale` and method calls. `tests/bc.rs` now compares
  printed output byte for byte, and counts how many of CigScript's own
  scripts lower.
- **CIR lowers to the register bytecode, first part (#31).** With the
  `vm` feature, `src/bc` lowers a verified CIR module to the bytecode the
  cig runtime's VM runs, and the format crate's verifier checks every
  module before it leaves: constants, `roll`/`stick` slots and moves,
  arithmetic, comparison and short-circuit logic, `if`/`else if`/`else`,
  `while`, `break`, `continue`, pulls and lambdas that capture nothing,
  calls to them and to builtins, `snuff`, and step marks with the line
  table. Anything else is refused with its construct and position.
  `--emit bc` prints the disassembly (goldens in `tests/bc/`).
  `tests/bc.rs` runs each lowered program in the VM and holds its values,
  errors, positions and step-budget stops to the tree-walker's.
- **Step marks in CIR (#33, #31).** Lowering opens every statement but a
  `pull` with a `step`, and every loop body with a `step.iter`, one for
  each tick of the interpreter's step counter, at its span; `--emit cir`
  prints them. The verifier keeps them: a loop body opens with exactly
  one `step.iter` (V11), and a pass that drops a mark from a block that
  keeps anything else breaks T3. `tests/cir.rs` has
  `the_marks_a_run_passes_are_the_steps_the_tree_walker_counts`, which
  checks a script's marks against cig's own count and, for every
  `--max-steps` short of the total, its stopping line.
- **Map literals and indexes keep the interpreter's error order and
  positions in CIR (#31).** A computed map key is checked by a new
  `key` instruction right after it, before the entry's value, as the
  tree-walker does, so a bad key raises before a later value can. An
  index, an indexed store and a map's computed keys carry their
  operands' own spans (the verifier's V2 checks them; `--emit cir`
  prints them as `idx@`, `obj@`, `key@`), so the right line and column
  survive copy propagation and folding. `tests/cir.rs` holds both to
  the tree-walker: `a_computed_key_is_checked_before_the_next_value`,
  `a_computed_key_runs_its_effects_before_the_next_value_reads_them`,
  `an_index_keeps_its_operands_positions_through_the_passes`.
- **The pass framework in its final shape (#33).** Each pass is its own
  module under `src/cir/pass/`. `Kind::class` sorts every instruction,
  from its kind and its operands' types, into pure, may raise, effect
  or step mark. T1 and T2 now hold only what is not pure, so pure code
  may move, merge or vanish. The new rule T4 removes an operation that
  may raise only where the verifier proves it cannot: constant operands
  that the interpreter's arithmetic folds to the constant left in its
  place. `dead-pure` prunes by class, so an unused `a / b` stays and
  raises where the interpreter raises. `fold-consts` and `dead-pure` have
  goldens (`tests/cir/fold-consts/`, `tests/cir/dead-pure/`) and broken
  twins. `each_pass_has_a_negative_test_that_is_caught` runs the twin of
  every pass in `pass::NAMES`, and `remarks_name_their_sites` holds
  `--remarks` to a golden.
- **The bench's peak memory is the program's own (#30; carton 0.2.0 row 10).** Linux folds
  the parent's peak into a child's at `exec`, and the bench held the runtime it had read
  (15.8 MB for cig 1.21.0), so every row's peak was at least the bench's: CI read 24.7 to
  25.0 MB on cig 1.20.0's runtime and 28.3 to 28.4 MB on 1.21.0's for hello and every other
  small program alike. That is the "+3.5 MB on every program" 0.4.0 shipped as an accepted
  exception; the programs' own peaks had moved more (hello 5.2 to 13.9 MB, a dry run). The
  bench now lets go of the runtime's bytes before it runs anything, and takes each side's
  peak from one more run that is not timed: on Linux it forks and sets the child's mark back
  to what it has resident (`/proc/self/clear_refs`) before `exec`. Timed runs start as
  before. `a_benchmarks_peak_memory_is_its_own_not_the_benchs` holds it (docs/BENCHMARKS.md,
  "How a benchmark is measured").
- **Compiled peak memory has a budget (CigCompile 1.0 row 6).** `cigcompile bench` reports
  "peak memory of a compiled hello", under 14 MB, held on Linux: 5.9 MB on the runtime whose
  heap starts in small pages once the file is cold, 11.5 MB straight after the build on a
  kernel that maps a new file in large page-cache folios, 17.5 MB on cig 1.21.0 as released.
  `a_compiled_hello_over_its_memory_budget_is_missed` holds it. The budget is held from the
  first cig after 1.21.0, whose runtime starts a short program's heap in small pages again;
  on cig 1.21.0 as released a hello peaks at 14 to 18 MB, by the machine, and the row reads
  `not yet`.

## 0.4.0 — 2026-11-12

Programs for cig 1.21.0; CigCompile joins the cig family's shared
plumbing, installed through ciginstaller (and brought back out the
same way), its crashes join cig's one queue, and its bench runs on
the family's shared harness with regression, memory and trend gates.
`.cigar` files build at a strength; `cigcompile trial <new>` compares
two compilers side by side when a project pins a newer carton; and
the licence moves to FSL-1.1-ALv2 for every release from this one on.

- **Programs for cig 1.21.0.** The pinned runtime moves to cig 1.21.0's
  release (cig-script's notes for 1.21.0 say what the interpreter gained).
  The runtime a compiled program embeds is cig 1.21.0, so its
  `cigcompile verify` row prints `cig-v1.21.0-<target>`, and the pass,
  the SBOM and `cigcompile audit` name the same version. **The licence
  travels with the runtime.** Cig 1.21.0 is the first FSL-1.1-ALv2
  cig release, so the cig inside a 0.4.0
  program carries FSL-1.1-ALv2 too, not Apache-2.0; the SBOM reports
  it (`src/sbom.rs::runtime_license`) and the shipping guide's
  licence block has the split by cig release. A program built on an
  older cig with `--runtime` still carries that cig's own licence.
- **`cigcompile bench` on the family's harness (#68).** `bench/bench.toml` measures
  build, programs (each of 21 compiled and interpreted, on one runtime), start-up, size,
  artefacts and passes, and `cigcompile bench` is a front end of `cig bench` for
  `--manifest`, `--watch`, `--timings`, `--stats`, `--syscalls`, `--group`, `--cig` and
  `--against <ref>`; every flag it had still runs the set harness unchanged (`--against` of
  a saved `.json`, `--current` and `--trend` stay the regression gate). The set is read from
  the pinned cig's `bench/compute`, each file held to `bench/set.sha256` (`bench/set.sh`);
  `bench/prep-program.sh` builds each program on the `cig` the interpreted side runs and
  refuses unless `cigcompile verify` finds those exact bytes in it; `--syscalls` names a
  compiled-against-interpreted gap that is the allocator's `allocator, not the compiler`
  (cig-script#153); a build writes its phases to `CIG_TIMINGS_FD` as v1 lines. A nightly run on
  cig-script's reusable workflow (`bench-nightly.yml`) keeps the history on `bench-history`.
  Timings are reported, never gated. `tests/bench_front.rs` and `src/bench.rs` have
  `cigcompile_bench_flags_still_work`, `set_comes_from_the_pinned_cig`,
  `same_runtime_for_both_sides`, `allocator_gap_is_named` and `build_phases_on_the_fd`
  (docs/BENCHMARKS.md, "On the family's harness").
- **A crash in cigcompile joins the family's one queue (cig-installer#10).** A panic is written
  into cig's ashtray as a report from `cig-compile`, handed over the way `cigo` does it (`cig
  crash submit --origin cig-compile --repo otmof-ops/cig-compile`), or, with no `cig` on the
  machine, written in the same schema (built with cig's own crash code, so the redaction is cig's:
  every path a shape, the command line only the words cigcompile knows). `ciginstaller crash list`
  shows it and `ciginstaller crash send` files it here. Nothing is sent by the crash itself, and
  `reports = never` (the installer's setting, `CIG_REPORTS`, `CIGI_REPORTS`, cig's own config, or a
  machine lock the installer reports) saves nothing. `src/crash.rs` has the tests: a deliberate
  panic in a child of the test binary leaves one report with `origin` `cig-compile`, and every way
  of saying `never` leaves none.
- **Pins choose the compiler, and a trial checks a new one (#15).** A project pinned with
  `cigar = "1.0"` in `cigar.toml` or a `.cigar-version` builds with the cigcompile of the carton
  that holds that cigar, after 1.1 is installed too: the installer picks (the shim and
  `ciginstaller which` read the key), cigcompile never reads a pin
  ([docs/decisions/0003-pins-and-trial.md](docs/decisions/0003-pins-and-trial.md)).
  `cigcompile trial <new>` asks the installer where carton `<new>`'s cigcompile is, builds a
  scratch copy of the project with both and runs its tests, and prints what differs first: the
  output of `test`, the plan of every program (`--dry-run`), and, with `--differential <dir>`
  and no codegen flag different, a corpus really run by both. It pins nothing and ends with
  `ciginstaller pin carton <new>`; exit `0` the same, `1` differs, `3` it could not run, `127` no
  installer. `tests/trial.rs` has the cases; a compiled program's `compiler` and `cig` fields are
  asserted in `tests/cli.rs` (#6).
- **`.cigar` files and `--strength` (cigar-script#7).** `cigcompile build x.cigar` checks
  the file with the `cigarscript` crate (a git dependency on cigar-script, pinned as cigscript
  is) at the strength it declares, and compiles the CigScript it lowers to; `--strength mild |
  medium | full` overrides the declaration (turning down lists every use above the strength,
  `E1101`, exit 2). A `.cig` script builds as before and ignores `--strength`; a folder build
  takes both kinds. A mild file may `use` a medium module, and a wrong-typed value at that
  boundary stops the program with `E1210`. `strength full` asks once per project (the answer is
  kept in the person's state folder, never in the project); a build with no terminal never asks
  and says so once; `strength_full_warning = off` in the person's config turns it off.
  `tests/cigar.rs` has the cases, `every_cigscript_script_builds_as_mild_unchanged` over the
  `CIGSCRIPT_SRC` corpus; `DIFF_AS=cigar` runs the differential suite on every script as a
  `.cigar` file.
- **The benchmark programme's gates (#30).** `cigcompile bench --against <main.json>` is the
  regression gate: exit 1 when a non-noisy benchmark is more than 5% slower than `main`'s, the
  set's geometric mean more than 2%, or peak memory or allocations more than 10% over, each by a
  one-sided Mann-Whitney test of the raw samples (`--json` now carries them as `samples_ms`), so
  noise does not trip it; `--current` compares two saved results without running, and `--against`
  repeats to pool interleaved rounds. `bench-gate.yml` runs the fast set (`--only`) on `main` and
  on the pull request round by round and comments the table; `bench.yml` keeps the nightly
  history as the `bench-history` artifact and `bench --trend <dir>` fails after five slower nights
  in a row. `--alloc <runtime>` adds allocation counts, from a bench-only runtime built with
  `--features alloc-count` (a counting global allocator; a release build has none). Every report
  names Python, Node and Rust with their versions, or says one is not installed. Renamed to the
  issue's names: `a_wrong_output_fails_before_timing`, `every_benchmark_has_an_expect_file`,
  `the_markdown_report_renders`; new: `the_regression_gate_trips_at_five_percent`,
  `a_noisy_benchmark_is_not_gated` and the tests beside them (docs/BENCHMARKS.md, "The gates").
- **License: FSL-1.1-ALv2 from the next release.** The code moves from Apache-2.0 to
  the Functional Source License 1.1 with an Apache-2.0 future license: free to
  use, study, change and share, not to sell or to offer in a competing
  product or service, and each version becomes Apache-2.0 two years after it
  is made available. Every release through v0.3.0 stays Apache-2.0 and can't be taken back; the last Apache-2.0
  commit is the tag `apache-2.0-last`, and [LICENSING.md](LICENSING.md) holds
  the table. `LICENSE` is the publisher's text, `LICENSES/FSL-1.1-ALv2.txt`
  carries it beside the others, and `NOTICE`, `REUSE.toml`, the Cargo
  `license` fields, every SPDX header, the README and the trademark policy
  say the same. Documentation stays CC BY 4.0. The cig inside a compiled program carries its own release's license; docs/shipping.md and the README say so, and leave the question of Competing Use to the License's text. Contributions now come in
  under the contributor agreement (`.github/CLA`, signed by a comment and
  recorded by the `cla` workflow) instead of the DCO. Decision record:
  `docs/decisions/0002-licence.md` (cig-installer#27).

- **Installed by ciginstaller.** The README and getting-started guide no
  longer teach a manual download, checksum and install; they name
  `ciginstaller install pack builder` (or `install carton`), `ciginstaller
  update` and `ciginstaller uninstall cigcompile`. Releases, asset names
  and checksums are unchanged.
- **`cigcompile __doctor [--json]`** (hidden): the checks only cigcompile
  can make, for `ciginstaller doctor --tools`. It is read-only, runs
  nothing, always exits 0, and reports the pinned cig runtime, the build
  index, the humidor, fetched runtimes and OpenSSH.
- **Bugs** go to `ciginstaller bug cigcompile` once the installer has it;
  the bug template and SUPPORT.md say so, and suggest `cigcompile reduce`.
- **`cigcompile report [args]`** is the short way in to `ciginstaller bug
  cigcompile`: it runs it with the arguments, stdio inherited, and passes
  its exit code through. With no ciginstaller it says so and exits 127.
  Messages that ask for a bug report name `ciginstaller bug cigcompile` (or
  `cigcompile report`), with the issues link as the fallback.

## 0.3.0 — 2026-11-09

Programs for cig 1.20.0; program passes; a signed build that writes
everything or nothing; ten more benchmarks; and guides, a logo and
diagrams that put CigCompile beside the rest of the cig family.

- **Programs for cig 1.20.0.** The pinned runtime is cig 1.20.0's release,
  with cig 1.19.0's under it: passes (checked once, trusted while what
  they read holds), the tin hidden from boxed hops, a seal key that
  rotates and wipes itself, a keys folder that is private and checked
  (`E721`), a run history that stays quick as it grows, and `cig runs
  --verify` reading every journal (cig-script's notes for 1.19.0 and
  1.20.0 say it all).
- **Program passes** (cig-script#186). `build --pass` writes
  `<program>.pass` beside each program: a sealed pass from this
  machine's tin naming the program by sha256, its script, its cig, what
  built it and its target, and the SBOM's sha256 with `--sbom`. `verify
  --pass` holds it to the program and says who made it; another machine
  trusts it through its allowed signers (`cig pass key --kinds program`
  prints the line), and checking makes no key on a machine without one.
  It goes through the same all-or-nothing staging as `--sign`, and a
  build without `--pass` that replaces the program takes the old pass
  away.
- **`build --sign` is all-or-nothing** (#66). A build with `--sign`
  checks the signer up front (`ssh-keygen` on this machine, the key file
  readable, E1004 before anything is written) and writes each output
  (program, `.sig`, SBOM, `.cdx.json.sig`, OCI image, `.deb`) to a
  staging folder beside `--out`. The files move into place only once
  every step has succeeded. A failing sign, SBOM or emit leaves `--out`
  exactly as it was, including an earlier signed program and its `.sig`
  byte for byte, and the error names what is still there (`nothing was
  written: out/fib is still the program from before (signed)`). The
  same rule holds for `--sbom` and `--emit oci`/`deb` without `--sign`.
  A program and its signature always match: a build that does not sign
  and replaces a program takes away the `.sig` (and the SBOM's) beside
  it, which signed the program from before.
- **Ten more benchmarks for #30.** `regex-ish`, `json-deep`, `strbuild`,
  `richards`, `deltablue`, `burn-mixed`, `orchestrate` and `startup-0`,
  `startup-1`, `startup-10` join the set, each with its `.expect` output
  and, where a language can say the same, Python, Node and Rust
  references that print the same bytes. `orchestrate` is
  cig-orchestrator's own 12.5k-line `orchestrate.cig` (the differential
  suite's copy) run with `help`, and a benchmark can now take
  arguments. The six that take a size read `args[0]` and ship a
  `.expect5x`: the harness runs them at 1x and 5x and reports `compute
  ms`, the slope between the medians, apart from start-up. No new CI
  jobs, no schedules.
- **Guides and the family's look** (#70). A logo, a social preview, a
  diagram of a build's stages and a terminal of a real session, drawn in
  the cig family's colours; a README in the shape of cig-orchestrator's;
  and the guides it points to: getting started, every command, shipping
  a program, how it works, troubleshooting by error code, and the
  roadmap. Every output shown is a real run's.

## 0.2.0 — 2026-11-08

Programs for cig 1.18.0, checked, signed and read back for their
hardening; images and packages of them; two more passes; and the tools
the rest of the roadmap builds on.

- **Programs for cig 1.18.0.** The pinned runtime is cig 1.18.0's release:
  a faster interpreter (scopes and range loops, 10% to 40% on the
  benchmark set), `--seal-key-fd` and the rest of its tin, and a program
  puts back a stretch of its own runs with `--unburn-last N`,
  `--unburn-since AGE` and `--unburn-to <run>` (cig-script's notes for
  1.17.0 and 1.18.0 say it all).
- **CigScript's burn tests, run on compiled programs** (#6). A `burns` job
  on Linux and macOS runs cig-script's own pack, hop and wall suites, and
  the tin, seal, ledger, box, unburn and journal tests of its CLI suite,
  with every `cig run` building the script with this cigcompile and
  running the program. Skipped are the tests whose subject is the
  interpreter's own command line (a pinned script handed to another cig,
  a crash report's argv, golden text naming `cig run`).
- **`cigcompile verify <program>`** (#40) checks a program is what a build
  makes, part by part, and runs nothing: the runtime against the sha256 of
  cig's release assets this compiler pins (or a cig given with
  `--runtime`), the payload against its trailer and record (and the
  script, with `--script`), and the whole file against the bytes a build
  of those parts writes. Each part is `ok`, `DIFFERS` or `unchecked`; the
  exit is 1 when one differs.
- **`cigcompile audit <program>`** (#40) reads the hardening a program
  carries from its headers: ELF's PIE, RELRO, a stack that is not
  executable, CET or BTI and PAC; Mach-O's PIE, stack and code signature,
  each slice of a universal one; PE's ASLR, NX, Control Flow Guard and
  Authenticode signature. It only reports: the exit is 0 whatever it
  finds, and `--json` gives each part.
- **`build --sbom`** (#40) writes a CycloneDX 1.5 file beside each program,
  naming its runtime (cig's release asset, by version and sha256) and its
  script, with no time and no build path in it.
- **`build --timings[=trace.json]`** (#37) tables where a build's time went,
  phase by phase, and writes a Chrome trace on request.
- **`build --watch`** (#37) builds, then builds again each time a script
  is saved, until it is stopped.
- **`build --emit oci`** (#41) writes beside the program an OCI image of
  it, `<program>.oci.tar`: a scratch image of one file, the program, as
  its entrypoint, for Linux targets. `docker load -i` or `podman load -i`
  it, then run `localhost/<name>:latest`. Every time in it is zero and
  every owner root, so the same build writes the same bytes.
- **`build --json-progress`** (#12) says each step as it happens, one JSON
  object a line on stderr: the data the window will read.
- **`--emit cir` takes `-O0`, `-O1` and `-O2`, `--passes a,b,c` and
  `--passes-diff`** (#33): the passes by level or by name, in order, and a
  unified diff of what each one changed.
- **`cigcompile reduce <script>`** (#33, #39) cuts a script down to the
  smallest one that is still interesting, for a bug report: by default,
  that its program differs from it; with a command after `--`, that the
  command exits 0 on the candidate. Every candidate still passes `cig
  check`.
- **`cigcompile targets`** (#41) says each machine's stage, how CI proves
  its programs (run on its own runner, or built and not run), and what a
  program there lacks (the box is Linux's).
- **The differential suite reaches further** (#39): floats, the edges of
  i64 and their overflows, text past ASCII, closures made in loops, and
  values leaving through `finally`; three edge programs written by hand run
  in every suite, and 3,000 seeds are checked to make only programs `cig
  check` accepts.
- **Metamorphic tests** (#39): a generated program and variants of it that
  must mean the same (its variables renamed, its integer constants split
  into sums, dead declarations between its statements) must print the same
  and exit the same. At stage A that holds the interpreter to it; a later
  stage's programs will be held to it too.
- **`build --sign <key>` and `verify --signature <sig>`** (#10). A build
  with `--sign` writes a detached SSH signature of every program it made,
  `<program>.sig`, made with `ssh-keygen -Y sign` and the namespace
  `cigcompile-program`: a signature made here cannot be replayed as a git
  or generic file signature, and one made with another namespace fails to
  verify. `<key>` is an ssh private-key file, or a public-key file with
  `ssh-agent` holding the private one. With `--sbom`, the SBOM is signed
  too (`<program>.cdx.json.sig`).
- **`verify` gains a `signature` part.** `--signature <file>` holds the
  signature to a program by `ssh-keygen -Y verify` (with
  `--allowed-signers <file>` and `--identity <id>`) or by
  `-Y check-novalidate` (without one, reported `unchecked`). A bad
  signature exits 1 like any other difference.
- The Apple Developer ID and Authenticode parts of signing are a separate
  step: they need identities an operator holds, not something a compiler
  can build on its own (cig-script#153).

- **Two more CIR passes:** `copy-prop` folds chains of immutable copies
  (`stick a = b` uses `b`), and `sccp` empties the dead side of an `if`
  whose condition is a known boolean constant. Both run at `-O1` and
  `-O2`, between `fold-consts` and `dead-pure`, and `--passes` names them
  alongside the others. Neither changes behaviour: `copy-prop` only
  propagates through slots that are neither mutable nor captured, and
  `sccp` leaves a dead branch alone when emptying it would delete an
  effect (T3 catches that shape). Golden and negative tests sit under
  `tests/cir/copy-prop/` and `tests/cir/sccp/`.
- **`--emit cir-opt`, `--remarks` and `cigcompile bench <script>`** (#38).
  `--emit cir-opt` names the IR after the passes (at stage A it reads as
  `--emit cir`, so stage B can split them without a new flag). `--remarks`
  says on stderr what each pass did or left alone, a summary a pass and a
  line per change with its place, JSON lines with `--json`; a pass with no
  remarks of its own is said as having changed the IR or not.
  `cigcompile bench <script>` times one script, interpreted against
  compiled, through the same statistics as the benchmark set.
- **`build --emit deb`** (#41) writes beside a Linux program a `.deb` that
  installs it to `/usr/bin/<name>`: ar, tar and gzip, every time zero and
  every owner root, so the same build writes the same bytes; `--pkg-version`,
  `--pkg-maintainer` and `--pkg-description` fill its control file, and the
  architecture comes from the target. **`cigcompile package --brew` or
  `--scoop`** writes a Homebrew formula or a Scoop manifest for a release's
  assets, from flags or a JSON manifest.
- **Determinism checks and a real-world corpus** (#39): 34 float cases whose
  output IEEE-754 decides and 10 map insertion-order cases, each compared
  byte for byte between `cig run` and the compiled program; cig-orchestrator's
  scripts run in the differential suite at entry points that touch nothing.

## 0.1.2 — 2026-11-07

- **Programs for cig 1.16.1.** Its box makes the forwarder's listener
  before the hop starts, so a program's hop in the registry network that
  connects at once reaches the forwarder instead of being refused (a
  compiled program's forwarder is the program itself, and slower to start
  than `cig`).

## 0.1.1 — 2026-11-07

- **Programs for cig 1.16.0.** Its box records a refused connection before
  it answers it, so a program's hop that is refused is always said; run
  records can be pruned after every run (`keep_runs`, `keep_days`); and
  `verify_sample` checks objects from the whole tin after every burn.
- **A script whose name is not printable is refused** (E1009), before
  anything is written. cig refuses to run a program whose record holds a
  control or invisible character (otmof-ops/cig-script#137), and such a
  name can show on a terminal as another.

## 0.1.0 — 2026-11-07

Stage A: CigScript compiled into programs that run with nothing installed.
A program is the `cig` of the version this compiler pins (1.15.1) with the
checked script appended; it does exactly what `cig run` does, byte for
byte, through the same kernel, journal, plan and rollback.

- **`cigcompile build`** compiles a script, or every script in a folder,
  into a program (#9).
  - A build that changes nothing reads nothing and touches nothing: the
    build index.
  - `--check` checks the scripts and writes nothing.
  - `--emit=cir` prints the IR (#3).
- **Programs run with nothing installed** (#5). On Linux, a program's
  runtime is static, as cig's release is. A dynamically linked cig found
  here is passed over for the release, and the build says so when one is
  given by hand (#27).
- **Every machine cig is released for, from any machine** (#10).
  - `--target` builds for Linux x86_64, arm64 and armv7, macOS arm64 and
    x86_64, Windows x86_64 and arm64, and FreeBSD.
  - The runtime for another machine is cig's own release asset, accepted
    only at the sha256 this compiler pins.
  - `universal2-apple-darwin` makes one program for every Mac.
  - Each runtime is checked for the machine asked for: its kind of
    executable and its CPU.
- **The same bytes everywhere** (#9). A program records its script's file
  name only, so one script builds to the same bytes on any machine and by
  any path. CI builds on five machines and compares them.
- **`cigcompile test`** runs each program beside its script under
  `cig run` and says whether they agree. **`cigcompile clean`** removes
  only the programs a build of this path wrote (#28). **`cigcompile
  targets`**, **`fetch`** and **`bench`** list the machines, keep their
  runtimes, and measure the stage A budgets (#14).
- **The benchmark programme** (#30). `cigcompile bench` runs 19 benchmarks
  interpreted and compiled. Each output is checked first, then medians,
  spreads, the CV and peak memory are reported; `--ref` adds Python, Node
  and Rust references with the ratios, and `--markdown` and `--json` are
  the other formats. docs/BENCHMARKS.md has the set and the stage A numbers.
- **CIR** (#3): an IR where every effect is a structural `burn.op`, with a
  verifier (rules V1 to V10) and a transition check after every pass.
- **The differential suite** (#7). It runs every script CigScript carries
  under `cig run` and as a program, in a real run, a dry run, `--json` and
  `--plain`, and compares output, exit codes, the files left behind and
  the journals.
  - Every explain page, in each mode, is compared too.
  - So is CigScript's portability probe, compiled.
  - Every pull request runs 100 generated programs, and a nightly run
    takes a thousand from a new seed.
- **Fuzzing** (#16): the parser, the checker, the lowering and the program
  reader under libFuzzer, nightly, seeded with CigScript's own scripts.
- **The release** (#10). Assets for eight machines, each with its sha256
  and a build provenance attestation. Beside them: `LICENSE`, `NOTICE`,
  `THIRD-PARTY-NOTICES.md` and a CycloneDX SBOM of every crate compiled in.
