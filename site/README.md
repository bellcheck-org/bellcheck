# Bellcheck landing page

Open index.html directly or serve this directory as a static site. The bundled scene runs offline. WebGL 2 enables pointer interaction and animation. The static render is used when WebGL is unavailable.

To rebuild bell.js after editing scene.js, run these commands from site with Node.js installed.

```sh
npm install --no-save --no-package-lock three@0.180.0 esbuild@0.25.10
./node_modules/.bin/esbuild scene.js --bundle --minify --outfile=bell.js
```

Keep the Three.js license alongside the bundle. The sample report was generated from fixtures with the local target path shortened for publication.

The workflow carousel in tour.js is imported by scene.js. It supports arrow keys, swipe, manual playback and reduced motion. The workflow PNGs are static renders for browsers without WebGL.
