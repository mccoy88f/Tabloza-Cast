export const namespace = 'urn:x-cast:org.tabloza.event';
export const openType = 'OPEN_EVENT';
export const ackType = 'EVENT_RESULT';
export const demoEvent = 'demo';

export function decodeOpen(value) {
  if (
    value?.type !== openType ||
    typeof value.requestId !== 'string' ||
    !/^[a-zA-Z0-9-]{1,64}$/.test(value.requestId)
  ) {
    return null;
  }

  return { requestId: value.requestId, accepted: value.eventId === demoEvent };
}

export function registerReceiver(context, showEvent) {
  context.addCustomMessageListener(namespace, ({ senderId, data }) => {
    const request = decodeOpen(data);
    if (!request) return;

    if (request.accepted) showEvent();

    context.sendCustomMessage(namespace, senderId, {
      type: ackType,
      requestId: request.requestId,
      accepted: request.accepted,
    });
  });
}
