# Playing ZS-16 from the keyboard

The computer keyboard pushes the panel's buttons and encoders. Turning an
encoder stays with the mouse: drag it up or down, or scroll over it.

- [Before you start](#before-you-start)
- [Default layout](#default-layout)
- [Holding keys together](#holding-keys-together)
- [Changing the keys](#changing-the-keys)
- [The keymap file](#the-keymap-file)
- [Troubleshooting](#troubleshooting)

## Before you start

**Click the panel first.** Keys go to the plugin window only while it has
keyboard focus. Clicking anywhere on the panel gives it focus. When the window
loses focus, every key you were holding is let go, so nothing stays pressed.

**Keys are matched by position, not by letter.** The tables below name the keys
of a US keyboard. On another layout, use the key in the same place: on a French
AZERTY keyboard, step 9 is the key labelled `A` (where US has `Q`), and the
first encoder push is the key labelled `Q`.

**Holding a key does not repeat it.** A held key is one long press, as on the
hardware.

## Default layout

The keys copy the panel's shape: two rows of steps, the four encoders above
them, and the four letter buttons beside the encoders.

```
  1   2   3   4   5   6   7   8        steps 1-8   (top row)
  Q   W   E   R   T   Y   U   I        steps 9-16  (bottom row)
  A   S   D   F                        push encoders 1-4
  Z   X   C   V                        x  y  a  b
```

| Keys | Panel control |
| --- | --- |
| `1`–`8` | step buttons 1–8 |
| `Q` `W` `E` `R` `T` `Y` `U` `I` | step buttons 9–16 |
| `A` `S` `D` `F` | push encoders 1–4: tap to click, hold half a second or more for a long press |
| `Z` `X` `C` `V` | `x` `y` `a` `b` |
| left `Shift` | SHIFT |
| left `Alt` (`Option` on a Mac) | HYPER |
| `Space` | PLAY |
| `G` | REC |
| `F1` or `[` | FUNC 1 |
| `F2` or `]` | FUNC 2 |
| Arrow keys | D-pad |
| `Esc` | Back: leave the current menu or overlay |
| `F12` | open the key overlay (fixed, cannot be changed) |

The right `Shift` and `Alt` keys are free, so you can assign them yourself.

## Holding keys together

Hold keys exactly as you would hold buttons on the hardware. For example:

| Hold | Then | Does |
| --- | --- | --- |
| a step key | turn an encoder with the mouse | set a parameter lock on that step |
| a step key | tap an encoder key (`A`–`F`) | clear that parameter lock |
| `Shift` | tap an encoder key on the Sound screen | open MIDI learn for that parameter |
| `Shift` | `Z` / `X` / `F1` | sound presets / track kits / CTAG plugin browser |
| `Alt` / `Option` | turn an encoder | fine adjustment |
| `Alt` / `Option` | `G` | sample the audio input |

A button pressed with the mouse and held with a key at the same time counts as
one press. The button is let go when both are released.

## Changing the keys

1. Click the panel, then press `F12`. The panel dims and shows each control's
   keys on it. The screen shows the instructions.
2. Click the control you want to change. Its label turns yellow. To change
   the Back key, which has no button, click the screen.
3. Press the new key. It replaces the control's old keys. Press more keys to
   add them; one control can have several keys.
4. Press `Esc` or click an empty part of the panel to finish with that
   control, then pick another one or press `F12` to close the overlay. (While
   Back is selected, `Esc` is taken as a key for it; click elsewhere instead.)

Other things you can do in the overlay:

- **Remove a control's keys:** select it and press `Backspace`.
- **Restore the default layout:** with nothing selected, press `Backspace`
  twice.
- **Find out what a key does:** with nothing selected, press it. The screen
  shows which control it pushes.

A key can push only one control. If you give a control a key that another
control was using, the screen says which control lost it.

Changes are saved as soon as you make them and apply to every project and every
instance of the plugin opened afterwards.

## The keymap file

The keys are stored in `keymap.json`, next to the `user` folder:

| System | File |
| --- | --- |
| macOS | `~/Library/Application Support/zerosize-audio/ZS-16/keymap.json` |
| Windows | `%APPDATA%\zerosize-audio\ZS-16\keymap.json` |
| Linux | `~/.zs-16/keymap.json` |

If `$TBD16_USER_ROOT` is set, the file is in that folder's parent instead.
There is no file until you change a key; without one, the default layout is
used. Delete the file to go back to the defaults.

You can also edit the file by hand, for example to copy your layout to another
computer. Each control lists its keys:

```json
{
  "version": 1,
  "bindings": {
    "play": ["Space"],
    "rec": ["KeyG", "Enter"],
    "shift": ["ShiftLeft", "ShiftRight"],
    "step1": ["Digit1"]
  }
}
```

- Controls left out of the file keep their default keys. An empty list,
  `"rec": []`, leaves a control without a key.
- Control names: `step1`–`step16`, `encoder1`–`encoder4`, `x`, `y`, `a`, `b`,
  `shift`, `hyper`, `play`, `rec`, `func1`, `func2`, `up`, `down`, `left`,
  `right`, `back`.
- Key names are the standard
  [`KeyboardEvent.code`](https://developer.mozilla.org/en-US/docs/Web/API/UI_Events/Keyboard_event_code_values)
  names, which describe the key's position on a US keyboard: `KeyA`–`KeyZ`,
  `Digit0`–`Digit9`, `F1`–`F11`, `Space`, `Enter`, `Tab`, `Backspace`,
  `Escape`, `ShiftLeft`, `ShiftRight`, `AltLeft`, `AltRight`, `ControlLeft`,
  `ControlRight`, `ArrowUp`, `ArrowDown`, `ArrowLeft`, `ArrowRight`,
  `BracketLeft`, `BracketRight`, `Semicolon`, `Quote`, `Comma`, `Period`,
  `Slash`, `Backslash`, `Backquote`, `Minus`, `Equal`, `Numpad0`–`Numpad9`
  and the other numpad keys, `Home`, `End`, `PageUp`, `PageDown`, `Insert`,
  `Delete`.
- `F12` cannot be assigned.

If the file cannot be read, for example because of a typo, the plugin uses the
default layout and says why the next time you open the overlay. It does not
overwrite your file until you change a key.

## Troubleshooting

**Nothing happens when I press a key.** Click the panel so the plugin window has
keyboard focus. Some hosts keep certain keys for themselves (often `Space` for
their own transport); if your DAW does, give PLAY another key, or check the
DAW's option for sending keys to plugin windows.

**`F1`, `F2` or `F12` do nothing on a Mac.** On many Mac keyboards the function
keys control brightness and volume unless you hold `fn`. Hold `fn` with them,
use `[` and `]` for FUNC 1 and FUNC 2, or turn on "Use F1, F2, etc. keys as
standard function keys" in System Settings → Keyboard.

**`Cmd` shortcuts.** On macOS, keys pressed while `Cmd` is held always go to the
host, so its shortcuts keep working.

**A key seems to be stuck.** Click outside the plugin window and back in; losing
focus lets go of every key.
