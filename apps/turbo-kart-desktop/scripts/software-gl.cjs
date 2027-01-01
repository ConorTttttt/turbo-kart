// Test computers without a graphics card (E4_SOFTWARE_GL=1 in e4-desktop.mjs): lets Chromium
// draw WebGL in software. Preloaded into an unpackaged main process only.
const Module = require('node:module');
const load = Module._load;
Module._load = function (request, ...rest) {
  const loaded = load.call(this, request, ...rest);
  if (request === 'electron' && loaded?.app?.commandLine) {
    Module._load = load;
    loaded.app.commandLine.appendSwitch('enable-unsafe-swiftshader');
  }
  return loaded;
};
