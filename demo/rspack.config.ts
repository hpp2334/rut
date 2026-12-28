import type { RspackOptions } from "@rspack/core";
import { CopyRspackPlugin, HtmlRspackPlugin, rspack } from "@rspack/core";
import { ReactRefreshRspackPlugin } from "@rspack/plugin-react-refresh";

// react-refresh is a DEV-SERVER feature: its runtime ($RefreshReg$/
// $RefreshSig$) comes from `rspack serve`. A static `npm run build`
// bundle emitted the registration CALLS with no runtime — the shipped
// page died on load with "ReferenceError: $RefreshReg$ is not defined"
// and #root stayed empty (found by the phase-4 browser drive; the
// smoke's node bundle never mounts React, so it couldn't see it).
// npm sets npm_lifecycle_event per script, so the refresh machinery
// rides the `dev` lane only.
//
// The same split ships PRODUCTION React in dist (the journey audit's
// L-1 ride-along): the build lane is mode "production", so the
// development-only validators the M-1 profile caught burning ~27% of
// active CPU (warnInvalidARIAProps, the key-prop warnings, jsxDEV) are
// compiled out of the shipped bundle. The dev lane keeps mode
// "development" for refresh + HMR + the dev-only double-render checks.
// any `dev*` lane (dev, dev:channel, …) is a dev-server lane: refresh
// + HMR + dev React ride all of them, not just the bare `dev`
const isDevServe =
  process.env.npm_lifecycle_event?.startsWith("dev") ?? false;
// the demo-day tunnel lane: requests arrive with a Host header of
// `*.trycloudflare.com`, which dev-server's default `auto` allow-list
// rejects with "Invalid Host header" — the channel opens the list,
// local dev keeps the strict default
const isChannelServe = process.env.npm_lifecycle_event === "dev:channel";

const config: RspackOptions = {
  context: __dirname,
  entry: {
    main: "./src/main.tsx",
    e2e: "./src/e2e/harness.ts",
  },
  mode: isDevServe ? "development" : "production",
  devtool: isDevServe ? "source-map" : false,
  output: {
    filename: "[name].js",
    path: "./dist",
    clean: true,
  },
  resolve: {
    extensions: [".tsx", ".ts", ".js"],
  },
  module: {
    // the wasm-bindgen glue's `new URL('..._bg.wasm', import.meta.url)`
    // fallback never runs (the bindings always pass the artifact bytes
    // to init) — URL parsing off keeps rspack from emitting the
    // artifacts a second time as dead asset modules
    parser: { javascript: { url: false } },
    rules: [
      {
        test: /\.tsx?$/,
        exclude: /node_modules/,
        loader: "builtin:swc-loader",
        options: {
          jsc: {
            parser: { syntax: "typescript", tsx: true },
            transform: {
              react: {
                runtime: "automatic",
                // jsx vs jsxDEV rides the lane: the shipped bundle gets
                // the production jsx runtime (the dev validators die
                // with it), the dev server keeps the dev runtime
                development: isDevServe,
                refresh: isDevServe,
              },
            },
          },
        },
      },
      {
        test: /\.css$/,
        type: "css",
      },
      // the classics: example sources imported as strings
      // by demo/src/examples/index.ts — rut-ONLY since the no-sidecars
      // batch (expected rides inline in the case entries), so a leftover
      // `.expected` import fails the build loudly
      {
        test: /\.rut$/,
        type: "asset/source",
      },
    ],
  },
  plugins: [
    ...(isDevServe ? [new ReactRefreshRspackPlugin()] : []),
    new HtmlRspackPlugin({
      template: "./src/index.html",
      filename: "index.html",
      chunks: ["main"],
    }),
    new HtmlRspackPlugin({
      template: "./e2e.html",
      filename: "e2e.html",
      chunks: ["e2e"],
    }),
    // ship rut.wasm with the bundle (the runner probes it)
    new CopyRspackPlugin({
      patterns: [{ from: "public", to: "." }],
    }),
  ],
  devServer: {
    static: {
      directory: "public",
    },
    port: 8080,
    hot: true,
    ...(isChannelServe ? { allowedHosts: "all" as const } : {}),
  },
};

export default config;
