# Benchmarks

I ran all of these on my own PC: Ryzen 9 5950X, RTX 4080 SUPER, one 180 Hz and one 144 Hz monitor, Windows 11 build 26300. Every terminal had its default settings. If you run them on yours, I'd like to see the results.

## Run them

```powershell
powershell -ExecutionPolicy Bypass -File scripts\package.ps1
cargo build --release -p ricochet-bench
target\release\ricochet-bench.exe ricochet dist\Ricochet\ricochet.exe
target\release\ricochet-bench.exe alacritty "C:\Program Files\Alacritty\alacritty.exe"
target\release\ricochet-bench.exe conhost
target\release\ricochet-bench.exe wt
```

Don't touch the keyboard or mouse while it's going. `wt` is Windows Terminal and `conhost` is the old CMD window.

Put `start`, `output`, `latency` or `move` at the end to run one test. The output test prints 16 MB, and you can change that with `RICOCHET_BENCH_MB`.

## Against Alacritty and the CMD window

Ricochet 0.0.1 and Alacritty 0.17.0, on the evening of 18 December 2026. I took turns between the terminals. Where there are two numbers, I ran it twice.

| | Ricochet | Alacritty | CMD window |
| --- | --- | --- | --- |
| Key press to screen (ms) | 4.5, 4.2 | 4.4, 4.7 | 6.7, 7.6 |
| Window appears (ms) | 58, 60 | 300, 307 | 73 |
| Program running in it (ms) | 174, 175 | 396, 402 | 86 |
| `type` a 1 MB file (ms) | 757, 783 | 945, 938 | 2147, 1985 |
| Output test, plain text (MB/s) | 33, 37 | 13, 13 | 0.3, 0.3 |
| Output test, colour (MB/s) | 27, 22 | 9, 9 | didn't finish |
| Output test, Unicode (MB/s) | 36, 32 | 13, 12 | 0.5, 0.4 |
| Memory for a new window (MB) | 114 | 147 | 3 |

Times are medians. The output test used 1 MB here, because the CMD window ran out of time on 16 MB. Ricochet gets faster with more text: 55 MB/s plain, 34 colour and 59 Unicode at 16 MB.

## Moving and resizing the window

Ricochet used to feel bad when I moved it around my desktop, so I added a test for it. It moves or resizes the window 240 times, once per screen refresh. "Waiting" is how long the terminal makes Windows wait each time. "Update" is the gap between two pictures, and 5.5 ms is as good as a 180 Hz screen gets. "Busy" is with a program printing the whole time.

| Median (ms) | Ricochet before | Ricochet now | Alacritty | CMD window |
| --- | --- | --- | --- | --- |
| Move, waiting | 0.8 | 0.7 | 0.8 | 0.8 |
| Move while busy, waiting | 1.5 to 10.4 | 0.8 | 1.0 | 2.4 |
| Move while busy, update | 5.5 to 15.9 | 5.5 | 5.4 | 5.7 |
| Resize, waiting | 4.1 | 1.7 | 1.6 | 2.0 |
| Resize, update | 10.8 | 5.5 | 5.5 | 5.7 |
| Resize while busy, waiting | 6.5 to 36.6 | 2.1 | 2.1 | 6.2 |
| Resize while busy, update | 11.1 to 42.6 | 5.6 | 5.6 | 10.4 |

## Against Windows Terminal

These are from earlier the same day, with Windows Terminal 1.25.3131. Don't mix them with the numbers above. My PC was slower in the evening, and the same build of Ricochet scored lower too.

| | Ricochet | Alacritty | Windows Terminal |
| --- | --- | --- | --- |
| Key press to screen (ms) | 3.1, 3.3, 3.1 | 3.5, 3.6, 3.5 | 8.1 |
| Slowest 10% of key presses start at (ms) | 3.7, 4.8, 3.9 | 4.6, 4.4, 4.3 | 12.3 |
| Window appears (ms) | 68 | 296 | 174 |
| Program running in it (ms) | 169 | 382 | 175 |
| Output test, plain text (MB/s) | 76 | 16 | 207 |
| Output test, colour (MB/s) | 41 | 12 | 57 |
| Output test, Unicode (MB/s) | 82 | 14 | 143 |
| Memory for a new window (MB) | 114 | 201 | didn't measure |

Windows Terminal was already open in the background, so it didn't have to start from nothing like the other two did. That's also why I couldn't measure its memory for one window.

Alacritty's output numbers are from 1 MB of text, because it didn't finish 16 MB in time. I don't know why. At 1 MB Ricochet got 47, 32 and 47 MB/s.

Ricochet opened in 53 ms before I added tabs, settings and search, and in 68 ms after. I measured its key presses again at that point and got 3.5 ms.

## Reading the numbers

Key press to screen starts when Windows gets the key and stops when Windows shows the new picture. It's 120 key presses per run. Your keyboard and monitor add their own delay on top. At 180 Hz you wait about 2.8 ms on average just for the next refresh, so there isn't much left to win.

Most of Ricochet's lead over Alacritty on output is down to Microsoft's newer ConPTY, which I ship with it. With the one built into Windows, Ricochet drops to 14, 9 and 12 MB/s.

Windows Terminal is still the fastest at printing a lot of text. What holds Ricochet back is the emulator library, which manages 78 to 135 MB/s on its own. You can check that with `cargo run --release -p ricochet-term --example parse_speed`.
