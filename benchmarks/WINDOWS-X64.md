# Windows x64 CLI performance

Measured on an AMD Ryzen 7 7840HS, Windows 11 build 26300, Rust 1.89.0 (MSVC release), Python 3.13.5, psutil 7.2.2 and Uvicorn 0.52.0. The previous Rust column uses the binary at `b2a4779`; the new binary includes the runtime changes through `ef030fe`.

## End-to-end results

Each cell shows median / p95 milliseconds. Each workload had one warm-up and five measured runs per CLI with alternating execution order. With five observations, p95 is the slowest sample. Both Rust binaries were under the same temporary directory on C:. Python ran from its installation on C: with the reference script on D:. All CLIs ran from a disposable project on D:. These figures include process creation and capture of stdout. The machine had normal background activity.

| Workload | Python | Previous Rust | New Rust |
| --- | ---: | ---: | ---: |
| Help | 138.3 / 144.9 | 58.3 / 66.3 | 60.0 / 69.4 |
| Invalid arguments | 100.4 / 112.2 | 48.4 / 53.9 | 50.1 / 60.4 |
| Default table | 1011.9 / 1060.7 | 66.0 / 70.1 | 65.1 / 68.2 |
| All JSON | 1127.3 / 1629.6 | 73.1 / 74.5 | 74.2 / 77.0 |
| Dev inspection | 1662.8 / 2296.2 | 84.7 / 141.5 | 88.2 / 132.5 |
| TCP | 952.4 / 1121.8 | 73.7 / 78.3 | 71.5 / 77.7 |
| UDP | 228.2 / 236.9 | 64.1 / 83.1 | 65.8 / 68.0 |
| Listeners | 553.9 / 559.4 | 63.7 / 67.5 | 67.8 / 76.8 |
| Filtered listener | 220.6 / 230.6 | 62.6 / 64.9 | 66.7 / 70.5 |
| Established | 221.0 / 224.7 | 63.1 / 64.7 | 60.9 / 63.9 |
| Combined filters | 228.1 / 234.7 | 61.0 / 63.1 | 61.6 / 65.2 |
| No matches | 234.1 / 257.8 | 62.7 / 69.7 | 67.3 / 70.7 |
| Detail | 262.4 / 273.2 | 71.8 / 78.4 | 72.4 / 73.5 |
| Tree | 389.9 / 414.1 | 87.3 / 92.0 | 86.4 / 89.0 |
| Detail and tree text | 359.3 / 371.9 | 84.3 / 91.5 | 83.5 / 84.8 |
| Free TCP | 211.2 / 223.5 | 52.6 / 58.0 | 51.2 / 55.9 |
| Free UDP | 225.0 / 233.3 | 53.3 / 55.7 | 53.3 / 54.8 |
| Free TCP and UDP | 231.4 / 237.3 | 54.8 / 57.1 | 55.1 / 56.0 |
| Dev preview | 343.6 / 371.1 | 105.5 / 108.3 | 105.5 / 111.1 |
| All-project preview | 371.1 / 382.6 | 109.0 / 118.7 | 115.0 / 121.1 |
| Exact port preview | 374.2 / 383.8 | 110.4 / 124.8 | 113.3 / 121.5 |
| Redirected confirmation | 343.8 / 356.7 | 104.5 / 110.7 | 105.9 / 108.7 |
| Watch text first frame | 215.4 / 241.9 | 55.8 / 60.6 | 51.2 / 63.2 |
| Watch text refresh interval | 1020.1 / 1022.4 | 1021.2 / 1023.1 | 1007.1 / 1011.8 |
| Watch JSON first frame | 241.3 / 261.7 | 53.1 / 59.3 | 60.0 / 61.1 |
| Watch JSON refresh interval | 1022.8 / 1024.0 | 1019.7 / 1026.1 | 1006.2 / 1011.8 |
| Forced dev cleanup | 1190.2 / 1202.2 | 847.4 / 855.4 | 854.1 / 862.7 |
| Unknown owner refusal | 385.0 / 418.9 | 99.6 / 106.8 | 101.3 / 115.0 |
| Uvicorn reload cleanup | 1508.9 / 1544.6 | 890.8 / 909.7 | 887.2 / 896.5 |
| Other project refusal | 388.1 / 441.1 | 98.0 / 108.0 | 96.8 / 108.0 |
| Uvicorn selector | 227.0 / 234.8 | 66.9 / 71.3 | 66.6 / 69.1 |
| Exact process preview | 345.2 / 396.8 | 108.2 / 110.2 | 106.3 / 107.7 |
| Node selector | 258.6 / 271.1 | 72.0 / 79.4 | 67.0 / 71.3 |
| Two-server dev cleanup | 1363.9 / 1379.5 | 900.0 / 903.5 | 903.1 / 908.9 |
| Established TCP cleanup | 1195.2 / 1216.3 | 852.0 / 872.0 | 848.7 / 858.8 |
| Dense UDP free search | 234.4 / 246.5 | 369.3 / 391.1 | 67.9 / 71.4 |
| Confirm cleanup | 1214.6 / 1229.5 | 847.0 / 849.5 | 844.6 / 852.0 |
| Cancel cleanup | 380.3 / 385.0 | 105.2 / 120.0 | 104.2 / 107.8 |
| Interrupt watch | 250.8 / 266.4 | 67.9 / 81.6 | 72.6 / 86.6 |
| Explicit TCP cleanup | 1173.8 / 1196.2 | 841.0 / 849.7 | 839.9 / 856.1 |
| Explicit UDP cleanup | 1177.0 / 1293.1 | 840.5 / 870.4 | 849.3 / 854.0 |

The watch refresh rows include the configured one-second interval. The new scheduler accounts for the time spent producing each frame. Termination timings include the 700 ms verification wait. Fixture startup, typing time and private console creation are excluded. Checks cover finite representative workloads for each CLI mode; process counts, port occupancy, machine load and filesystem layout vary in practice.

## Executable location

A separate seven-sample comparison used byte-identical copies of the final Rust executable with the same filename. Each caller used the same disposable project directory. Values below are end-to-end medians in milliseconds.

| Workload | Python | Rust on checkout volume D: | Rust on profile volume C: |
| --- | ---: | ---: | ---: |
| Help | 118.6 | 299.5 | 54.5 |
| Filtered listener | 248.1 | 303.8 | 67.6 |
| Dev preview | 369.9 | 322.6 | 112.6 |

Earlier suspended-process measurements showed that launch overhead could occur before Rust entered `main`. The location experiment does not identify the Windows component responsible. For a deployment decision, measure the executable in the directory from which users will actually run it.

## Dense port search

A separate in-process experiment isolated the UDP search. The harness held 512 consecutive loopback bindings and varied the starting offset. It alternated release builds, discarded the first measurement in each batch, and measured 28 searches per implementation at each offset.

| Occupied ports before the first candidate | Previous Rust median (ms) | New Rust median (ms) |
| ---: | ---: | ---: |
| 1 | 1.79 | 1.99 |
| 16 | 11.93 | 12.97 |
| 32 | 21.64 | 12.79 |
| 128 | 82.39 | 13.13 |
| 512 | 329.20 | 12.90 |

After 16 failed probes, the search takes one owner-table snapshot per selected protocol and skips known occupied candidates. It still performs all required exclusive binds before reporting a port as available. [Windows UDP owner tables](https://learn.microsoft.com/en-us/windows/win32/api/iphlpapi/nf-iphlpapi-getextendedudptable) and [exclusive socket binding](https://learn.microsoft.com/en-us/windows/win32/winsock/using-so-reuseaddr-and-so-exclusiveaddruse).

## Reproduction

Use the archived checkout for the original Python CLI and benchmark harness. Build each measured revision with `cargo build --release --locked` and put the two executables in the same directory. From the archived checkout, install the test extra with `py -3 -m pip install -e ".[test]"` and run the command below. Node.js on PATH enables the Node selector workload. [Archived benchmark and CLI source](https://github.com/couldbeharshith/port-zap/tree/d5b63be)

```powershell
py -3 benchmarks/compare.py --samples 5 --baseline C:/bench/previous.exe --rust C:/bench/pz.exe --output timings.json
```

Use `--only "Dense UDP free search"` to repeat one workload. Console confirmation and Ctrl+C use an isolated Windows console. All termination workloads launch their own disposable servers.
