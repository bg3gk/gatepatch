# GatePatch candidates

## Vulkan load crash

Two loads failed in `SwapLevel` with `STATUS_INVALID_HANDLE`. Both used GateKit Host, one with GatePatch and one without, on different saves. Load the same save in vanilla BG3, with Host alone and with Host plus GatePatch. Compare fault stacks and trace which worker waits on the handle and who closes it before assigning a cause.

## Photo Mode

- **Shutter feedback.** Can the next shot capture the flash? Repeat during visible feedback and after it ends in HDR10 and SDR, with and without GatePatch. Match each request to its encoder input and saved PNG. Test this independently of HDR colour correction.
- **Grey shots.** A fully grey burst photo is reported, with display mode unknown. Vulkan photos without GatePatch show a neutral veil in HDR10 and SDR. Check whether scene detail survives under the veil or disappears completely in rapid repeats.
- **Bright shots.** One rapid DX11 HDR10 repeat with GatePatch showed lifted shadows and muted reds. Compare the same static background at matching shutter phases with GatePatch on and off. Check where the brightness change first appears. A shared cause with grey shots remains unproven.

## Achievements with mods

GateKit profiles request eligibility by default through Host on supported builds. Check that turning it off is respected. Test normal loads and missing-mod warnings with and without Script Extender. Preserve warnings and avoid applying a second fix. With the account owner’s consent, meet the usual achievement requirements and verify the unlock in Steam independently of Host status.

## Dialogue skipping

Repeated Space presses might select an unintended reply or start combat. Try single and repeated skips as choices appear. When answers are hidden and `ContinueAnswer` exists, compare it with `Highlight` and the submitted reply. Distinguish normal Continue from an ordinary choice and verify the resulting branch.

## Individual patch settings

Consider optional switches within the single GatePatch package. With two patches, disable one, restart and verify that only the selected fix stops working. Re-enable it and check both effects.
