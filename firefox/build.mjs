import { copyFile, mkdir, readFile, writeFile } from "node:fs/promises";
import { build } from "esbuild";

const channel = process.env.COMMONPLACE_CLIPPER_CHANNEL ?? "dev";
if (channel !== "dev" && channel !== "production") {
  throw new Error("COMMONPLACE_CLIPPER_CHANNEL must be dev or production");
}
const dev = channel === "dev";
const name = dev ? "Commonplace Web Clipper (Development)" : "Commonplace Web Clipper";
const host = dev ? "systems.thoughtfull.commonplace.dev" : "systems.thoughtfull.commonplace";
const { version } = JSON.parse(await readFile("package.json", "utf8"));
const manifest = {
  action: { default_icon: "icon.svg", default_title: name },
  background: { scripts: ["background.js"] },
  browser_specific_settings: {
    gecko: {
      data_collection_permissions: { required: ["browsingActivity", "websiteContent"] },
      id: `web-clipper${dev ? "-dev" : ""}@commonplace.thoughtfull.systems`,
      strict_min_version: "140.0",
    },
  },
  description: "Save articles with images, timestamped YouTube transcripts and PDFs to Commonplace.",
  icons: { 48: "icon.svg" },
  manifest_version: 3,
  name,
  optional_host_permissions: ["http://*/*", "https://*/*"],
  options_ui: { open_in_tab: true, page: "options.html" },
  permissions: ["activeTab", "nativeMessaging", "scripting"],
  version,
};
const options = {
  bundle: true,
  define: { COMMONPLACE_NATIVE_HOST: JSON.stringify(host) },
  format: "iife",
  legalComments: "linked",
  outdir: "dist",
  target: "firefox140",
};
await mkdir("dist", { recursive: true });
await Promise.all([
  build({ ...options, entryPoints: ["src/background.ts", "src/options.ts"] }),
  build({
    ...options,
    entryPoints: ["src/content.ts"],
    footer: { js: "CommonplaceClip.capture();" },
    globalName: "CommonplaceClip",
  }),
  copyFile("../linux/data/commonplace.svg", "dist/icon.svg"),
  copyFile("options.html", "dist/options.html"),
  copyFile("node_modules/defuddle/LICENSE", "dist/Defuddle-LICENSE.txt"),
  copyFile("node_modules/mathml-to-latex/LICENSE.md", "dist/MathML-to-LaTeX-LICENSE.txt"),
  copyFile("node_modules/temml/LICENSE", "dist/Temml-LICENSE.txt"),
  copyFile("node_modules/turndown/LICENSE", "dist/Turndown-LICENSE.txt"),
  copyFile("node_modules/@xmldom/xmldom/LICENSE", "dist/xmldom-LICENSE.txt"),
  writeFile("dist/manifest.json", `${JSON.stringify(manifest, null, 2)}\n`),
]);
