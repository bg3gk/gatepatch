---
uid: hdr_support
title: HDR Support
tags: [render, photomode, saves]
description: Fix washed-out Baldur’s Gate 3 Photo Mode screenshots and save previews on HDR10 displays with GatePatch for GateKit.
---

# HDR Support

[View the illustrated article on GatePatch](https://bg3gk.github.io/gatepatch/patches/hdr_support/)

With HDR10 enabled, a picture that looks vivid in Baldur’s Gate 3 can look grey when you open the saved PNG. You can see the same loss of contrast in the preview beside a new save.

## Photo Mode

Open Photo Mode with F9 using the default keyboard controls. Take a picture with Space, then open the saved PNG in an sRGB viewer. Compare the red light on the wall and the shadows around the character.

| Before | With HDR Support |
| --- | --- |
| [![Original Photo Mode PNG with faded shadows](media/photo-before.avif)](media/photo-before.avif) | [![New Photo Mode PNG with dark shadows and red light](media/photo-after.avif)](media/photo-after.avif) |

## Load Game

Create a new manual save. Open Load Game and select its row. The preview on the right shows the difference. Both panels below use the same display conversion for the entire interface.

| Before | With HDR Support |
| --- | --- |
| [![Load Game with a washed-out preview](media/load-before.avif)](media/load-before.avif) | [![Load Game with the corrected preview](media/load-after.avif)](media/load-after.avif) |

These are separate captures of the same scene on DirectX 11. The character can move slightly between pictures. Select an image to enlarge it. These sRGB illustrations have been reduced to 1920 × 1080 and compressed for the web.

## What changes

The game normally reduces captured HDR colour to eight bits before writing a picture. HDR Support keeps ten bits until it can convert a private copy from HDR10 to sRGB. The game continues to display HDR and writes its own PNG and WebP files.

[Install and compatibility details](../../../README.md#install) cover Steam build 27290467, DirectX 11 and Vulkan. The fix applies to new captures from a verified HDR10 source. It leaves existing files, external capture tools and unidentified surfaces alone.
