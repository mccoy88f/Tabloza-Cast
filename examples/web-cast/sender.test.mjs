import assert from 'node:assert/strict';
import test from 'node:test';
import { ackType } from '../../receivers/google-cast/protocol.mjs';

test('controller starts and stops only the session it opened', async () => {
  function button() {
    return { disabled: true, addEventListener(_type, listener) { this.click = listener; } };
  }
  const start = button();
  const stop = button();
  const status = {};
  const elements = { '#start': start, '#stop': stop, '#status': status };
  let current;
  let resume = true;
  let changed;
  let listener;
  let stops = 0;
  const session = {
    addMessageListener(_channel, callback) { listener = callback; },
    removeMessageListener() { listener = undefined; },
    sendMessage(channel, message) {
      listener(channel, JSON.stringify({
        type: ackType, accepted: true, requestId: message.requestId,
      }));
    },
    endSession(stopReceiver) {
      assert.equal(stopReceiver, true);
      stops++;
      current = undefined;
      changed({ sessionState: 'ended' });
    },
  };
  const context = {
    setOptions(options) { assert.equal(options.resumeSavedSession, false); },
    addEventListener(_type, callback) { changed = callback; },
    getCurrentSession() { return current; },
    async requestSession() {
      current = session;
      changed({ sessionState: resume ? 'resumed' : 'started', session });
    },
  };
  globalThis.document = {
    querySelector: (id) => elements[id],
    createElement: () => ({}),
    head: { append() {} },
  };
  globalThis.location = { search: '?appId=1234ABCD' };
  globalThis.window = {};
  globalThis.chrome = { cast: { AutoJoinPolicy: { PAGE_SCOPED: 'page' } } };
  globalThis.cast = { framework: {
    CastContext: { getInstance: () => context },
    CastContextEventType: { SESSION_STATE_CHANGED: 'changed' },
    SessionState: { SESSION_ENDED: 'ended', SESSION_STARTED: 'started' },
  } };

  await import('./sender.mjs');
  window.__onGCastApiAvailable(true);
  assert.equal(start.disabled, false);

  current = { endSession() { assert.fail('an unrelated session must remain untouched'); } };
  await start.click();
  stop.click();
  assert.equal(stops, 0);

  current = undefined;
  await start.click();
  stop.click();
  assert.equal(stops, 0);
  assert.equal(stop.disabled, true);

  current = undefined;
  resume = false;
  await start.click();
  assert.match(status.textContent, /accettata/);
  assert.equal(stop.disabled, false);

  stop.click();
  stop.click();
  assert.equal(stops, 1);
  assert.equal(stop.disabled, true);
});
