import { ackType, demoEvent, namespace, openType } from '../../receivers/google-cast/protocol.mjs';

export function requestEvent(session, { requestId, timeoutMs = 5000 }) {
  return new Promise((resolve, reject) => {
    let settled = false;
    const onMessage = (messageNamespace, wireMessage) => {
      if (messageNamespace !== namespace) return;

      let message;
      try {
        message = typeof wireMessage === 'string' ? JSON.parse(wireMessage) : wireMessage;
      } catch {
        return;
      }

      if (message?.type !== ackType || message.requestId !== requestId) return;
      if (message.accepted === true) finish();
      if (message.accepted === false) finish(new Error('Il ricevitore ha rifiutato la pagina evento.'));
    };

    const finish = (error) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      session.removeMessageListener(namespace, onMessage);
      if (error) reject(error);
      else resolve();
    };

    const timer = setTimeout(() => finish(new Error('Nessuna conferma dal ricevitore.')), timeoutMs);
    try {
      session.addMessageListener(namespace, onMessage);
      Promise.resolve(session.sendMessage(namespace, {
        type: openType,
        requestId,
        eventId: demoEvent,
      })).catch(() => finish(new Error('Invio della pagina evento non riuscito.')));
    } catch {
      finish(new Error('Invio della pagina evento non riuscito.'));
    }
  });
}
