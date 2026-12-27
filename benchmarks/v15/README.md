# AICode v1.5 checks

## Token use and interpreter time

The [raw results](results.json) come from one Windows x64 PC. Both compilers produced identical packed text for all 68 v1.4 examples and library files. Token counts sum the individual packed files, excluding trailing whitespace.

| Input | o200k_base | cl100k_base |
| --- | ---: | ---: |
| v1.4 shared files | 1,762 | 1,761 |
| v1.5 shared files | 1,762 | 1,761 |
| Default guide, both versions | 201 | 201 |
| Optional traits guide | 146 | 148 |
| Three pricing files | 295 | 297 |

The unchanged cart with three items at 250 cents returned 750. The median interpreter time over 12 samples per version was 1.047 µs on v1.4 and 1.050 µs on v1.5. The 0.003 µs difference is small enough that this test gives no clear evidence of a speed change. The pricing project performs different work. Selecting the two-for-one offer and returning its name and total took 1.823 µs. The tests rotate the order of the three runs. Timings exclude compilation, process startup and AI generation. Token counts measure packed source and guide size. No model was evaluated for accuracy or generation speed.

## Reproduce

Use the release executables with the original v1.4 package extracted into a separate folder. From the v1.5 repository root, run the following with Python 3.10 or newer. Only the first script requires `tiktoken` and the two encodings.

```powershell
python benchmarks/v15/measure.py target/portable-v14
python benchmarks/v09/compatibility.py --baseline target/portable-v14/aicode.exe
.\aicode.exe test examples/pricing
python benchmarks/v15/verify.py
```

The last command expects the native `pricing.exe` from the Windows package in the repository root. For a source build, export with `.\aicode.exe export examples/pricing target/pricing` and build the exported Cargo project in release mode. Copy the resulting executable to `pricing.exe`.

The compatibility test matched all 2,191 replies across 16 programs, including 317 errors. The pricing check compares both backends with nine fixed cases and 1,000 deterministic cases from a Python reference calculation. Both matched all 1,009 inputs, including 120 expected errors. The script also compares the full interpreter and native replies, including error locations.
