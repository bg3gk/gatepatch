# GatePatch

GatePatch is a single GateKit mod. Its HDR Support patch corrects the colour of new Baldur's Gate 3 Photo Mode pictures and save previews while the game displays HDR10. It runs as a client engine provider in GateKit. The game still creates, encodes and stores each picture.

## Install

Use GateKit Manager 0.1.0-alpha.3 with Host enabled on Windows x64 and Steam build 27290467 (4.1.1.7854485). Close the game. No compiler or research tools are needed to play.

**Run all player commands from a folder with no `gatekit.toml` in it or any parent folder.** This applies to every launch, including after disabling GatePatch. Inside a project, even under `dist`, `gatekit run` can rebuild, replace and re-enable the package despite an explicit profile.

Check the GKM's SHA-256 against the checksum published with the release. Replace the example path with the absolute path to that verified file and `Player` with your existing profile name. Skip `install` if the package is already installed. Run one command at a time and stop on any error.

~~~text
gatekit validate "C:\Downloads\Gatekit_Gatepatch-0.1.0.gkm" --json
gatekit packages install -p Player "C:\Downloads\Gatekit_Gatepatch-0.1.0.gkm"
gatekit packages list -p Player --json
~~~

Stop if `gatekit/gatepatch` is missing or its `sha256` in the list differs from the `sha256` returned by `validate`. Both commands report the package content digest. The download check above uses the SHA-256 of the entire file.

A new GKM is selected by default. If you previously disabled this ID, run `gatekit packages enable -p Player gatekit/gatepatch` only when you want it back on. Check `enabled` in the list after any change. To play with the fix, also check that `active` is true. If it is false, resolve the reported `reason` before launching.

~~~text
gatekit run -p Player --renderer dx11
~~~

Use `--renderer vulkan` for Vulkan. To play without the fix, exit the game and run these commands from the same independent folder.

~~~text
gatekit packages disable -p Player gatekit/gatepatch
gatekit run -p Player --renderer dx11
~~~

Existing pictures and saves stay on disk. Disabling the provider leaves corrected previews readable. It cannot recover detail lost from earlier pictures.

## Compatibility

The provider uses GateKit ABI 2 and requires a Host that supports `CLOSE_ON_EXIT`. Older Hosts reject the binding declarations. The provider checks the executable identity, capture calls and signal used by the request. Native providers run in the game process.

### Check activation

To load a save directly with GatePatch enabled, use this launch command from the independent folder in place of the normal launch. Replace `SLOT_NAME` with a save slot in your profile.

~~~text
gatekit run -p Player --renderer dx11 --save "SLOT_NAME" --json
~~~

Check that `state` is `running`, `loaded` includes `gatekit/gatepatch` and `errors` is empty. Look for `HDR Support active (Host READY)` in the profile's plugin log for this launch. A loaded DLL or `claims staged` alone cannot confirm activation. Another provider can claim the same calls and prevent activation. If startup fails, check the reported conflict or unsupported component before retrying. With SDR active the provider passes captures through unchanged. It does not log every picture.

### Closing the game

If startup reports a page protection restoration error, `Restart required` or `Binding rollback failed`, **exit BG3 completely before continuing**. Check that the process has ended. A page may still be writable even if the original calls were restored. Resolve the startup error before trying again.

After activation, shutdown stops new corrections across the whole group. The provider keeps the capture calls and their relays installed until the process ends so an earlier request can reach the encoder. The game can still exit before it writes the picture. The provider refuses live removal after activation.

The message `HDR Support stopped accepting new corrections` confirms only the admission change. Host checks each retained call separately. Investigate any `Binding cleanup failed` message and wait for the game process to exit before relaunching.

| Component | Supported identity (SHA-256) |
| --- | --- |
| bg3_dx11.exe | `96c77045bd06acf4821a0e3c7a44938b51adba19b41d696289693878177c2791` |
| bg3.exe | `0df32923e017924500ffb0cf7434075fb0dbc9bec8d17c24e08147674e5990d8` |

The provider checks BG3's active scene, display lookup table and final composition pass. It supports the stock shaders and a single scene with its own output view. Custom shaders and wrappers are untested. Restart after switching display modes.

### Missing or faded pictures

DX11 uses the public DXGI and Direct3D interfaces to match BG3's current back buffer and device. Only one DXGI implementation has been tested. If the first check fails, BG3 keeps its normal capture path. The picture may look faded in HDR.

After the target changes to ten bits, a failed read or a second check that cannot confirm the resource can leave you **without a photo or preview**. DX11 discards those pixels. Vulkan can also finish a request without reaching the encoder. Check the new file or preview and retry the capture. A missing preview alone does not tell you whether the save succeeded.

Look for `HDR Support DX11 capture lost` or `HDR Support Vulkan capture` in the profile's `plugin.log`. Each reason appears at most once per launch, on the next keyboard event delivered to the provider or during normal shutdown. An abrupt exit or a late failure during shutdown can leave no message. These messages cover capture failures before encoding. BG3 still controls file writing.

Vulkan also requires a successful HDR10 swapchain creation in the game and matching image enumeration. If the surface changes after staging, the codec receives the current request's pixels narrowed to eight bits without HDR correction. The resulting picture can look faded.

## How it works

BG3 renders its shared capture pass into an eight-bit temporary target. With HDR10 active, that target loses two bits of each PQ channel and the encoder receives values intended for an HDR display. The provider preserves ten bits in the two temporary capture targets and maps a private copy to sRGB once. It never writes the displayed image.

Both backends use the GateKit SDK crate `gatekit-capture` for signal checks and colour conversion. It decodes full-range ST 2084, uses a 203 cd/m² reference white, converts BT.2020 into linear BT.709, applies gamut handling and a shoulder starting at 0.65, then quantizes sRGB. Row padding and alpha are handled separately. The original codec and completion path retain ownership.

The decision uses the selected surface and the SDR destination. Screen settings alone cannot identify that signal. The provider skips unrecognized sources, SDR, scRGB, HLG and destinations outside the supported PNG and WebP paths. It does not process arbitrary image files or screenshots taken by third-party tools.

## Coverage

The table summarizes earlier in-game checks of the capture paths. The packaged GatePatch release has not been tested in-game. The shared SDK implementation has been tested offline against the recorded inputs. The in-game checks used a 3840 × 2160 client on one HDR10 display with Windows HDR enabled and disabled. Each renderer and signal was tested with Host alone, with the package and after disabling it. The [illustrated guide](src/patches/hdr_support/README.md) uses native DirectX 11 photos and full Load Game views.

| Path | DirectX 11 | Vulkan |
| --- | --- | --- |
| HDR10 Photo Mode, dark and bright | Corrected | Corrected |
| HDR10 New Save dialog, PNG in memory | Corrected | Corrected |
| New HDR10 slot, embedded and external WebP | Corrected | Corrected |
| SDR Photo Mode and manual saves | Native ten-bit SDR path | Native eight-bit SDR path |
| Reload with provider disabled | Verified | Verified |
| Existing avatar portrait in manual saves | Preserved | Preserved |
| Fresh portrait generation | Separate target identified, live colour unknown | Separate target identified, live colour unknown |
| Pre-encoded save buffer | Untouched, producer unknown | Untouched, producer unknown |
| Deferred encoding | Private readback precedes dispatch, deferred branch unverified live | Job handoff tested with fixtures only |

Timing depends on the game's own capture and encoding work. A full-resolution photo can still interrupt gameplay. The provider runs its conversion on a capture request, leaves the presentation calls alone and adds no per-frame colour pass.

## Build from source

Use Windows x64, the MSVC toolchain, rustup and a matching GateKit Manager and SDK pair for `0.1.0-alpha.3` with `Binding::retain_on_exit`. The SDK contains independently versioned crates `gatekit-sdk` 2.0.0 and `gatekit-capture` 0.1.0-alpha.2. Start with a fresh copy of this project and keep the pinned Rust toolchain and Cargo.lock. From the project root, replace SDK_SHA256 with the published checksum and use the absolute path to the matching SDK archive. Manager installs the SDK into .gatekit on the first build. With the dependencies available, run

~~~text
gatekit --project gatekit.toml package --sdk-archive "C:\Downloads\GateKit-SDK.zip" --sha256 SDK_SHA256 --json
cargo fmt --check
cargo test --release --locked
cargo clippy --all-targets --locked -- -D warnings
gatekit validate dist/Gatekit_Gatepatch-0.1.0.gkm --json
~~~

The package command reports the archive digest. Validation reports the indexed content digest. Use the corresponding digest when comparing files or installed contents.

The GKM includes [LICENSE](LICENSE) and [THIRD_PARTY.md](THIRD_PARTY.md).
[Check the notices](site/README.md#dependency-notices) when updating dependencies.

## Contributing

Each patch has a Rust module, a README and optional media in [src/patches](src/patches/). Follow the [author guide](site/README.md) to add a patch or build the static catalog independently of the mod.
