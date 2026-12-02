import { registerReceiver } from './protocol.mjs';

const context = cast.framework.CastReceiverContext.getInstance();
const screen = document.querySelector('#event-screen');

registerReceiver(context, () => {
  if (!screen.hasAttribute('src')) screen.src = new URL('./event.html', import.meta.url);
  screen.hidden = false;
});

context.start({ disableIdleTimeout: true });
