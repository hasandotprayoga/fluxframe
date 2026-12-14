// Fixture G with Remotion's documented server-side API: bundle once, then
// renderMedia() once per row with inputProps. Matched encoder settings.
// Usage: node render-batch.mjs ROWS.json OUT_DIR
import { bundle } from "@remotion/bundler";
import { renderMedia, selectComposition } from "@remotion/renderer";
import { readFileSync } from "node:fs";
import path from "node:path";

const [rowsPath, outDir] = process.argv.slice(2);
const { rows } = JSON.parse(readFileSync(rowsPath, "utf8"));
const t0 = performance.now();
const serveUrl = await bundle({ entryPoint: path.resolve("src/index.ts") });
console.log(`bundle ${((performance.now() - t0) / 1000).toFixed(2)} s`);
for (const row of rows) {
  const inputProps = { sceneId: "bench-g", title: row.title, subtitle: row.subtitle, titleColor: row.titleColor, background: row.background };
  const composition = await selectComposition({ serveUrl, id: "bench-g", inputProps });
  const t = performance.now();
  await renderMedia({
    composition, serveUrl, inputProps, codec: "h264", crf: 20, x264Preset: "faster", pixelFormat: "yuv420p",
    colorSpace: "bt709", outputLocation: path.join(outDir, `${row.name}.mp4`),
  });
  console.log(`${row.name} ${((performance.now() - t) / 1000).toFixed(2)} s`);
}
console.log(`total ${((performance.now() - t0) / 1000).toFixed(2)} s`);
