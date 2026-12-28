# Indentforge demo and audio credits

We recorded two saves in Ghostty with Zsh, Starship, tmux and LazyVim using Omarchy’s Gruvbox theme. The demo project uses a 42-column limit, autoformat and extra Razor highlighting. Each save cuts directly to the formatted buffer. The highlights point out what changed. The terminal shows one check of two demo files.

The 305 ms figure is the [median of five CLI runs](https://github.com/ReynkeDeVos/indentforge/blob/v0.1.5/benchmarks/README.md#c-project-test) with Indentforge 0.1.4 on 682 C# files from MudBlazor. Each run included startup and file writes.

Both examples compiled with .NET 10 before and after formatting. On the [Razor example](../README.md#why-indentforge), RazorFmt 0.7.0 wrapped the button and formatted the method but left the click-handler lambda and inline CSS unchanged. We tested with `--split-code --wrap-attributes --max-line-length 42`.

The original 144 BPM track uses synthesized breakbeats, bass, chords and arpeggios. The key and mouse sounds were synchronized to the edit.

Both sound effects are available under [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/).

- [Aula F75 Max with Leobog Reaper switches](https://mechvibes.com/sound-packs/aula-f75-max-leobog-reaper-switch-2) by SL4RZX (Samuel Quiceno) on Mechvibes. We trimmed, pitched and filtered the samples to match the typing.
- [mouse-click-single-00.flac](https://freesound.org/people/pbimal/sounds/534103/) by pbimal, trimmed for the tab and pane switches.
