# stoat-tui

An **unofficial** third-party Rust terminal client for [Stoat](https://stoat.chat) (and self-hosted Stoat/Revolt servers). It is not officially endorsed by Stoat; use at your own risk.

Supports multiple accounts/instances at once, 2FA login, inline images/avatars (Kitty, Ghostty, WezTerm, Sixel, halfblocks), voice calls via LiveKit, Wayland screen sharing, clipboard image paste, and configurable file pickers.

## Install

```bash
curl -fsSL https://raw.githubusercontent.com/Rutytoi220/stoat-tui/master/scripts/install.sh | sh
```

Or with Cargo:

```bash
cargo install --git https://github.com/Rutytoi220/stoat-tui
```

On Arch Linux, make sure you have `alsa-lib` and `gtk3` installed if building from source (`wf-recorder` / `grim` / `zenity` are optional for screen sharing and file uploads).

## Usage

```bash
stoat-tui
```

Config is stored in `~/.config/stoat-tui/config.toml`.

### Main keys

- `Tab` / `Shift+Tab` — cycle panes (`Alt+1`..`5` to jump directly)
- `Ctrl+P` — quick switcher / command palette
- `i` / `Enter` — type / send message (`Esc` to leave input)
- `F2` — login / add account
- `S` / `F` / `G` — settings / friends / create group
- `c` — join or leave voice call (`m` mute, `d` deafen, `s` screen share, `f` fullscreen)
- `u` — upload file
- `Ctrl+C` — quit

## License

MIT
