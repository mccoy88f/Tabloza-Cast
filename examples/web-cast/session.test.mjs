import assert from 'node:assert/strict';
import test from 'node:test';
import { ackType, namespace, openType, registerReceiver } from '../../receivers/google-cast/protocol.mjs';
import { requestEvent } from './session.mjs';

function connectDemo({ deliver = true, fail = false, accept = true } = {}) {
  const listeners = new Set();
  let receive;
  let views = 0;
  let replies = 0;
  const session = {
    addMessageListener(channel, listener) {
      assert.equal(channel, namespace);
      listeners.add(listener);
    },
    removeMessageListener(channel, listener) {
      assert.equal(channel, namespace);
      listeners.delete(listener);
    },
    async sendMessage(channel, data) {
      assert.equal(channel, namespace);
      if (fail) throw new Error('test delivery failure');
      if (deliver) receive({ senderId: 'controller', data: accept ? data : { ...data, eventId: 'other' } });
    },
  };
  registerReceiver({
    addCustomMessageListener(channel, listener) {
      assert.equal(channel, namespace);
      receive = listener;
    },
    sendCustomMessage(channel, sender, data) {
      assert.equal(sender, 'controller');
      replies++;
      for (const listener of listeners) listener(channel, JSON.stringify(data));
    },
  }, () => { views++; });
  return { session, listeners, receive, views: () => views, replies: () => replies };
}

test('opens the allowlisted event and correlates the acknowledgement', async () => {
  const demo = connectDemo();
  await requestEvent(demo.session, { requestId: 'start-1' });
  assert.equal(demo.views(), 1);
  assert.equal(demo.replies(), 1);
  assert.equal(demo.listeners.size, 0);
});

test('rejects unknown pages without opening a screen', async () => {
  const demo = connectDemo({ accept: false });
  await assert.rejects(requestEvent(demo.session, { requestId: 'start-2' }), /rifiutato/);
  assert.equal(demo.views(), 0);
  assert.equal(demo.listeners.size, 0);
});

test('ignores malformed requests and acknowledgements from other requests', async () => {
  const demo = connectDemo({ deliver: false });
  demo.receive({ senderId: 'controller', data: { type: openType, requestId: '../invalid' } });
  assert.equal(demo.replies(), 0);
  const pending = requestEvent(demo.session, { requestId: 'start-3', timeoutMs: 20 });
  for (const listener of demo.listeners) {
    listener(namespace, JSON.stringify({ type: ackType, requestId: 'other', accepted: true }));
    listener(namespace, '{');
  }
  await assert.rejects(pending, /Nessuna conferma/);
  assert.equal(demo.listeners.size, 0);
});

test('reports transport failure and cleans up the listener', async () => {
  const demo = connectDemo({ fail: true });
  await assert.rejects(requestEvent(demo.session, { requestId: 'start-4' }), /Invio/);
  assert.equal(demo.listeners.size, 0);
});
