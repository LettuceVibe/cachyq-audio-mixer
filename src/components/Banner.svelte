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

  /** Each picture's own pixels, read once and kept: recolouring starts from
   *  them every time, never from an earlier result. */
  const sources = new Map<string, Promise<ImageData | null>>();
  function source(url: string): Promise<ImageData | null> {
    let got = sources.get(url);
    if (!got) {
      got = (async () => {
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
          return ctx.getImageData(0, 0, canvas.width, canvas.height);
        } catch {
          // No canvas or no decoder (a test environment): the picture as it is.
          return null;
        }
      })();
      sources.set(url, got);
    }
    return got;
  }

  async function recoloured(url: string, hex: string | null, d: number): Promise<string | null> {
    const src = await source(url);
    if (!src) return null;
    try {
      const copy = new ImageData(new Uint8ClampedArray(src.data), src.width, src.height);
      recolourPixels(copy.data, hex, d);
      const canvas = document.createElement("canvas");
      canvas.width = copy.width;
      canvas.height = copy.height;
      canvas.getContext("2d")?.putImageData(copy, 0, 0);
      const blob = await new Promise<Blob | null>((done) => canvas.toBlob(done, "image/png"));
      if (!blob) return null;
      const made = URL.createObjectURL(blob);
      // Decoded before it is shown, so the swap never shows an empty frame.
      const ready = new Image();
      ready.src = made;
      await ready.decode().catch(() => undefined);
      return made;
    } catch {
      return null;
    }
  }

  /** The recoloured copies now on screen; they are let go only after their
   *  replacements are up, so the banner never goes blank between two colours
   *  (it flickered while the dim was dragged). */
  let shown: string[] = [];
  /** Only the latest request's result is used; a newer one is asked for as
   *  soon as the one in hand is done, so a drag does not pile work up. */
  let wanted: { hex: string | null; d: number } | null = null;
  let busy = false;
  let alive = true;

  function show(p: string, t: string, made: string[]) {
    picture = p;
    tile = t;
    const old = shown;
    shown = made;
    for (const u of old) URL.revokeObjectURL(u);
  }

  async function work() {
    if (busy) return;
    busy = true;
    while (wanted && alive) {
      const job = wanted;
      wanted = null;
      const plain = (!job.hex || job.hex.toUpperCase() === MAIN_STOCK) && !(job.d > 0);
      if (plain) {
        show(pictureUrl, tileUrl, []);
        continue;
      }
      const [p, t] = await Promise.all([recoloured(pictureUrl, job.hex, job.d), recoloured(tileUrl, job.hex, job.d)]);
      const made = [p, t].filter((u): u is string => u !== null);
      if (!alive) {
        made.forEach((u) => URL.revokeObjectURL(u));
        break;
      }
      show(p ?? pictureUrl, t ?? tileUrl, made);
    }
    busy = false;
  }

  $effect(() => {
    wanted = { hex: color, d: dim ?? 0 };
    void work();
  });
  $effect(() => {
    alive = true;
    return () => {
      alive = false;
      for (const u of shown) URL.revokeObjectURL(u);
      shown = [];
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
