# Through Webb’s eyes

[The Webb example](../../examples/webb/) is a long, interactive field guide. Upload the entire folder so `index.html` can load the stylesheet, script and six local images. The CLI stages this package automatically because the assets exceed the inline limit.

## Save the first version

Run these commands from the repository root with the `pages` executable on your path. Replace the management origin and choose **My pages** during sign-in. The default permissions let the CLI save the example for a person to activate.

```sh
export PAGES_URL=https://pages.example.org
pages login
pages create-page examples/webb --name "Through Webb’s eyes" --json
```

Expect `status: "saved"`, `version_no: 1` and `activation_no: 0`. Keep the returned `page_id` for future updates. Open `version_url` while signed in, or go to **Drafts → Inactive versions**. Inspect the package and warnings, then choose **Preview**.

## Try the interactions

- Use the sticky chapter menu, then scroll through the article and check that the reading progress changes.
- Tab to the Hubble and Webb image divider and move it with the arrow keys.
- Switch infrared cameras, select a galaxy marker and try the Cosmic Cliffs detail controls.

Choose [Activate v1](../guide/versions.md#activate-a-version) to make the guide available to readers who already have access. Open it from the library and check the same interactions in the viewer.

## Save an update

After activating v1, edit a local copy of the package. Set `PAGE_ID` to the UUID returned for the first save. Confirm `active_version` is still 1 before using this example.

```sh
pages get --page "$PAGE_ID" --json
pages create-version examples/webb --page "$PAGE_ID" --expected-active-version 1 --message "Update the guide" --json
```

The saved version has its own `version_url`. Readers continue to see v1 until another activation. To try the agent workflow instead, [authorize activation before saving](agents.md#activate-a-version). See the [package reference](packages.md) for file limits and viewer restrictions or the [browser upload walkthrough](../guide/publishing.md#upload-from-the-browser).

## Image credits

Webb images by NASA, ESA, CSA and STScI. Hubble image by NASA and ESA. See [NASA’s first images](https://science.nasa.gov/mission/webb/webbs-first-images/) for the science behind the Webb observations.

The example uses six resized WebP copies. The [MIT License](../../LICENSE) covers the Pages software. The telescope images retain their original terms, including where they appear in screenshots.

- The slider uses `hubble.jpg` and `webb.jpg` from [Flet’s Hubble and Webb comparison](https://github.com/Flet/jwst-hubble-compare/tree/b945c5c120318d5fcbf03b630400d347c5b477ce). That project scaled and rotated the Hubble image to approximate the Webb view. Use the scientific data products for measurements.
- The other four files, `photo-2.webp` through `photo-5.webp`, correspond to `2.jpg` through `5.jpg` in the [Webb image collection](https://github.com/jamiew/webb-nft/tree/6553e6bb0c6dfe687c6a3e3e3c24768a0d892daa/packages/assets).
