# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.3](https://github.com/DipityCo/leonida-mods/compare/standout-customs-v0.1.2...standout-customs-v0.1.3) - 2027-01-02

### Added

- *(vise)* [**breaking**] give peds, vehicles and entities handle types of their own
- *(vise)* [**breaking**] stop a plugin when it panics

### Fixed

- *(vise)* [**breaking**] stop a plugin's hooks along with it
- *(vise)* [**breaking**] don't read a list in a hook once a native has run

### Other

- Merge pull request #9 from DipityCo/vise-typed-handles
- *(standout-customs)* use vise's Ped and Vehicle
- *(standout-customs)* add a workflow for release candidates
- *(standout-customs)* log the mod's version when it loads
- *(vise)* [**breaking**] hand over key presses only in the tick
- *(vise)* tighten the rules for giving a native a signature
- *(vise)* [**breaking**] remove NativeHook::is_installed
- *(vise)* go back to version 0.0.1

## [0.1.2](https://github.com/DipityCo/leonida-mods/compare/standout-customs-v0.1.1...standout-customs-v0.1.2) - 2026-12-30

### Added

- *(vise)* add signatures for a vehicle's loose props and tags
- *(vise)* add a stand-in for the game, to test code that calls natives
- *(vise)* [**breaking**] let a tick return an error, which stops the plugin
- *(vise)* [**breaking**] have natives return an Option for a missing handle
- *(vise)* name the native in the errors of its calls

### Fixed

- *(standout-customs)* let standouts into mod shops, and keep them whole there
- *(standout-customs)* show a look's loose props, and take them off with it

### Other

- *(standout-customs)* remove the preset menu from the debug tools
- *(standout-customs)* use vise's own error handling and missing handles
- *(vise)* say when a keyboard plugin gets no keys
- *(vise)* [**breaking**] remove the native tracer

## [0.1.1](https://github.com/DipityCo/leonida-mods/compare/standout-customs-v0.1.0...standout-customs-v0.1.1) - 2026-12-28

### Fixed

- check the compendium instead of kitcollected

### Other

- add all of a car's kits at once
- release standout-customs as a zip
- release only for features and fixes, with vise versioned on its own
- link the download and use the release notes in the changelog

## [0.1.0](https://github.com/DipityCo/leonida-mods/releases/tag/standout-customs-v0.1.0) - 2026-12-27

### Added

- **Mod shops sell the look of each standout vehicle you have discovered as a Full Kit for its base model.** A look is for sale only at the mod shop that specializes in its model, and only once your story has discovered that standout. The shop lists, prices and fits it like the game's own kits, under a name such as "Black Widow Emerus". This release covers 191 of the game's 281 standouts, and most of the rest are boats, aircraft and cars that no mod shop specializes in. A kit marked "Sold Out" has a part the game still has locked, because the mod never unlocks parts or looks early.
