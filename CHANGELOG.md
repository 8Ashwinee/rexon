# Changelog

All notable changes to Rexon. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versions follow
[Semantic Versioning](https://semver.org/). Release tags are signed with
`B4505C7C7841ECC12D7A0E9D0083083C32159A72`.

## [Unreleased]

## [0.1.2] — 2026-11-27

Feature release.

### Added
- HD Wallpapers: Wallhaven as a second store, with an orientation filter.
- Appearance: a Screen effects section with a live preview (on MATE, Xfce
  and LXQt through picom).
- Appearance: MATE metathemes and panel layouts; font presets and the
  document font on every desktop.
- Conky: a colour palette, a screen map to drag widgets, export to `.rxn`,
  Conky Studio themes, Wayland through XWayland.
- Razer Axon: library search, sorting, filters and covers; Axon wallpapers
  in Appearance.
- Steam: a Screensaver sub-tab for Big Picture; your own startup movies.
- Desktops: choose an X11 or Wayland session when installing.
- Languages: Simplified Chinese, French, Spanish and Ukrainian;
  right-to-left layout support; a user guide for every tab; the README in
  seven languages.

### Changed
- Wallpapers: the Wallpaper Engine tab follows waywallen 0.6.3 (the
  bundled-engine build ships Open Wallpaper Engine 0.3.4; the regular
  package takes the engine from the AUR). Wallpapers per monitor,
  auto-pause on battery, in game mode and in an inactive session, a shared
  playlist for Rexon's own wallpapers. Live wallpapers on Cinnamon 6.8
  Wayland.
- Global Themes show the desktop's own whole themes first, with real
  previews.
- GNOME extensions: the section is on par with Extension Manager.
- Desktops: panels, shortcuts and applets of every installed desktop are
  backed up before an install or switch; switching the login manager keeps
  autologin; MATE Menu instead of Brisk.
- Links in store descriptions and comments ask before opening a website.
- Code: consistent English naming and comments.

### Fixed
- Lock screens work out of the box on sway, Hyprland, niri, Wayfire, River
  and LXQt.

## [0.1.1] — 2026-11-02

Bug-fix release.

### Fixed
- Links on dark skins are readable: they use the skin's link colour
  instead of plain blue.
- The main window no longer shows up empty or transparent while Rexon
  starts.
- Starting Rexon from the menu while it already runs no longer leaves a
  busy cursor and a "starting" entry in the panel; the window has its icon
  in the taskbar on X11.
- Font weight and slant (for example "Sans Bold") are kept in the font
  picker, in global themes and in the title-bar fonts of Openbox, labwc and
  sway.
- Appearance: the accent and light/dark blocks scroll together with the
  theme grid, so the grid is never squeezed out.
- Paged grids (Steam backgrounds, themes, icons, cursors) always show full
  rows.
- Desktop comparison: the pair window fits its table; ratings use the same
  stars and gamepads everywhere.

## [0.1.0] — 2026-11-01

First public release.

### Added
- Installs, switches and removes desktop environments: KDE Plasma, GNOME,
  Cinnamon, Xfce, MATE, Budgie, Pantheon, COSMIC, LXQt, Deepin (Treeland),
  Hyprland, Sway, niri, River and Wayfire.
- The appearance settings of KDE Plasma's System Settings on every
  supported desktop: global themes, colour schemes, accent colour,
  light/dark on a schedule, application style, window decorations, fonts
  and a font manager.
- Themes, icons and cursors from Pling, Cinnamon Spices and the AUR; SDDM
  and Plymouth themes.
- Live wallpapers (video, web, scenes, Wallpaper Engine wallpapers you
  own), powered by waywallen.

[Unreleased]: https://github.com/wehrwolfmann/rexon/compare/v0.1.2...HEAD
[0.1.2]: https://github.com/wehrwolfmann/rexon/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/wehrwolfmann/rexon/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/wehrwolfmann/rexon/releases/tag/v0.1.0
