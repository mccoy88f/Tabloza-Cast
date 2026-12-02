'use strict';

const { platform, arch, report } = require('node:process');
const { optionalDependencies } = require('./package.json');

function codedError(code, message, cause) {
  return Object.assign(new Error(message, { cause }), { code });
}

function loadBinding() {
  const libc = platform === 'linux'
    ? (report.getReport().header.glibcVersionRuntime ? '-gnu' : '-musl')
    : '';
  const name = '@tabloza/unycast-' + platform + '-' + arch + libc;
  if (!Object.hasOwn(optionalDependencies, name)) {
    throw codedError('UnsupportedPlatform', 'No UnyCast binary is available for ' + platform + '/' + arch + libc);
  }

  let bindingPath;
  try {
    bindingPath = require.resolve(name);
  } catch (error) {
    if (error.code !== 'MODULE_NOT_FOUND') throw error;
    throw codedError('MissingNativeBinding', 'Install the optional platform package ' + name, error);
  }
  return require(bindingPath);
}

const binding = loadBinding();

function rethrow(error) {
  const details = /^\[UnyCast:([A-Za-z]+)\] (.*)$/s.exec(error.message);
  if (!details) throw error;
  throw codedError(details[1], details[2], error);
}

function nativeCall(operation) {
  try {
    const result = operation();
    return result instanceof Promise ? result.catch(rethrow) : result;
  } catch (error) {
    return rethrow(error);
  }
}

function milliseconds(value, maximum, name) {
  if (!Number.isSafeInteger(value) || value < 1 || value > maximum) {
    throw codedError('InvalidSource', name + ' must be an integer from 1 to ' + maximum);
  }
  return value;
}

async function discover({ timeoutMs = 4000 } = {}) {
  return nativeCall(() => binding.discover(milliseconds(timeoutMs, 30_000, 'timeoutMs')));
}

function options(device, mode = 'media') {
  return nativeCall(() => binding.options(device, mode));
}

async function probeMedia(endpoint) {
  return nativeCall(() => binding.probeMedia(endpoint));
}

async function play(endpoint, { url, mimeType }) {
  const session = await nativeCall(() => binding.play(endpoint, url, mimeType));
  return Object.freeze({
    endpointId: session.endpointId,
    protocol: session.protocol,
    async status() {
      return nativeCall(() => session.status());
    },
    async stop() {
      return nativeCall(() => session.stop());
    },
  });
}

function watch({ scanTimeoutMs = 4000, intervalMs = 2000 } = {}) {
  const nativeWatch = nativeCall(() => binding.watch(
    milliseconds(scanTimeoutMs, 30_000, 'scanTimeoutMs'),
    milliseconds(intervalMs, 60_000, 'intervalMs'),
  ));
  return {
    async next(timeoutMs = 8000) {
      return nativeCall(() => nativeWatch.next(milliseconds(timeoutMs, 60_000, 'timeoutMs')));
    },
    async stop() {
      return nativeCall(() => nativeWatch.stop());
    },
  };
}

module.exports = { discover, options, probeMedia, play, watch };
