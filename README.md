# Vitreous

Plays pictures and video on the screen of a Corsair LCD Cap (Elite Capellix coolers, USB `1b1c:0c39`), without iCUE.

![The eye while Claude Code is quiet, works, has just finished and needs an answer](eye.png)

It is a small player in Rust, a window in WPF and an icon by the clock. There are five choices:

| Choice | On the pump |
|---|---|
| Automatic | The monitor while a game or anything else fills the screen; otherwise the eye while Claude Code works, waits for an answer or has just finished; otherwise trailers when nobody has touched the PC for ten minutes; otherwise the monitor |
| HAL eye | An eye that shows what Claude Code is doing: red while it works, amber when it needs an answer |
| Monitor | How busy, hot and hungry the CPU and the GPU are, in a glass with a liquid in it. The readings come from the service of Meniscus, a separate program that is not public. Without it no new pictures come, so use the eye, trailers or a video rather than Automatic |
| Trailers | One trailer after another from a film library with a `trailers` folder in each film's folder (`.mkv` or `.mp4`) |
| My video | Any video or GIF, looped |

The eye reads the status files Claude Code keeps in `.claude\sessions`. Nothing leaves the PC.

## Needs

- Windows 10 or 11, and a processor with AVX2
- iCUE closed: both want the same screen
- [ffmpeg](https://ffmpeg.org) on the PATH, for trailers and videos
- To build: Rust, the .NET 8 SDK, and [Dock UI](https://github.com/DockingOnly/dock-ui) next to this repo's folder

## Build

```powershell
cargo build --release
```

```powershell
dotnet publish window -c Release -o out
```

If Dock UI is somewhere else, add `-p:DockUi=<the full path of its folder>` to the second one.

Put `target\release\vitreous.exe` and `out\Vitreous Window.exe` in one folder, then make the first choice and start the player:

```powershell
.\vitreous.exe eye
```

```powershell
.\vitreous.exe
```

For trailers, and for Automatic, which plays them, put a file `movies.txt` next to them with one line in it: the film library's folder, without quotes, saved as plain UTF-8 (Notepad's default). Without it no new pictures come while trailers are due.

To have it at every sign-in, let Task Scheduler start `vitreous.exe` when you log on, with "Stop the task if it runs longer than" turned off. While something is wrong, `vitreous.log` next to it says what.

## How the screen works

It is a HID device that takes JPEGs of 480 by 480 in reports of 1024 bytes:

| Bytes | |
|---|---|
| 0–2 | `02 05 03` |
| 3 | 1 in a picture's last report, otherwise 0 |
| 4–5 | the report's number within the picture, little-endian |
| 6–7 | how many bytes of the JPEG follow, little-endian |
| 8– | those bytes |

It shows a picture every 33.6 ms and stalls for 100 ms when too many come too soon, so Vitreous sends at most one every 33.65 ms.

## Licence

[PolyForm Strict 1.0.0](https://polyformproject.org/licenses/strict/1.0.0) (full terms in [LICENSE](LICENSE)): you may read and use it for noncommercial purposes, but not change it, build on it or redistribute it. Dock UI, which the window is built with, has the same licence.

Commit `d43ee20` was released under the MIT License and stays available under it.

Vitreous has nothing to do with Corsair or Anthropic.
