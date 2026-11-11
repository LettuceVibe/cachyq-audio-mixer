<script lang="ts">
  /** The top bar's banner artwork (chapter 50 §4.1): the owner's Night skyline
   *  picture in pieces, so that it fits any width: a repeated stretch of
   *  skyline underneath, the picture's left end (logo and dials) from the
   *  left and its right end from the right, each stopping short of the
   *  wordmark, and the wordmark's own piece placed over them. Decorative.
   *
   *  The picture follows the MAIN APP colour: it is recoloured pixel by pixel
   *  once when it loads and again whenever the colour changes, never per
   *  frame; with the stock colour it is drawn as it is. */
  import pictureUrl from "../assets/banner/night-skyline.png";
  import tileUrl from "../assets/banner/night-skyline-tile.png";
  import { MAIN_STOCK, recolourPixels } from "../lib/utils/mainColor";

  let { color = null, dim = 0, markX = undefined }: { color?: string | null; dim?: number | null; markX?: number | null } = $props();

  /** The pictures in force: the files themselves, or recoloured copies. */
  let picture = $state(pictureUrl);
  let tile = $state(tileUrl);

  async function recoloured(url: string, hex: string | null, d: number): Promise<string | null> {
    try {
      const img = new Image();
      img.src = url;
      await img.decode();
      const canvas = document.createElement("canvas");
      canvas.width = img.naturalWidth;
      canvas.height = img.naturalHeight;
      const ctx = canvas.getContext("2d");
      if (!ctx) return null;
      ctx.drawImage(img, 0, 0);
      const data = ctx.getImageData(0, 0, canvas.width, canvas.height);
      recolourPixels(data.data, hex, d);
      ctx.putImageData(data, 0, 0);
      return await new Promise((done) => canvas.toBlob((b) => done(b ? URL.createObjectURL(b) : null), "image/png"));
    } catch {
      // No canvas or no decoder (a test environment): the picture as it is.
      return null;
    }
  }

  $effect(() => {
    const hex = color;
    const d = dim ?? 0;
    if ((!hex || hex.toUpperCase() === MAIN_STOCK) && !(d > 0)) {
      picture = pictureUrl;
      tile = tileUrl;
      return;
    }
    let gone = false;
    const made: string[] = [];
    void Promise.all([recoloured(pictureUrl, hex, d), recoloured(tileUrl, hex, d)]).then(([p, t]) => {
      for (const u of [p, t]) if (u) made.push(u);
      if (gone) return made.forEach((u) => URL.revokeObjectURL(u));
      picture = p ?? pictureUrl;
      tile = t ?? tileUrl;
    });
    return () => {
      gone = true;
      made.forEach((u) => URL.revokeObjectURL(u));
    };
  });
</script>

<div class="art tile" style:background-image="url({tile})" aria-hidden="true"></div>
<div class="art lefthalf" style:background-image="url({picture})" aria-hidden="true"></div>
<div class="art righthalf" style:background-image="url({picture})" aria-hidden="true"></div>
<div
  class="art wordmark"
  class:hidden={markX === null}
  class:centred={markX === undefined}
  style:background-image="url({picture})"
  style:left={markX === undefined || markX === null ? undefined : `${markX}px`}
  aria-hidden="true"
></div>

<style>
  .art {
    position: absolute;
    top: 0;
    bottom: 0;
    background-size: auto 34px;
    background-repeat: no-repeat;
    pointer-events: none;
  }
  .art.tile {
    left: 0;
    right: 0;
    background-repeat: repeat-x;
  }
  /* Each side piece stops short of the picture's wordmark (x 1120 to 1440 of
     2560), or a wide banner would show its first and last letters a second
     time beside the centred piece; the skyline strip fills what is between. */
  .art.lefthalf {
    left: 0;
    width: min(50%, calc(1120px * 34 / 50));
    background-position: left top;
  }
  .art.righthalf {
    right: 0;
    width: min(50%, calc(1120px * 34 / 50));
    background-position: right top;
  }
  /* The piece of the picture that holds the wordmark: x 1120 to 1440 of 2560. */
  .art.wordmark {
    width: calc(320px * 34 / 50);
    background-position: calc(-1120px * 34 / 50) top;
  }
  .art.wordmark.centred {
    left: calc(50% - 160px * 34 / 50);
  }
  .art.wordmark.hidden {
    visibility: hidden;
  }
</style>
