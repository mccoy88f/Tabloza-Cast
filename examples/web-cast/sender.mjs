import { requestEvent } from './session.mjs';

const start = document.querySelector('#start');
const stop = document.querySelector('#stop');
const status = document.querySelector('#status');
const appId = new URLSearchParams(location.search).get('appId');
let context;
let ownedSession;
let pending = false;
let startedSession;

function updateButtons() {
  start.disabled = !context || pending || Boolean(context.getCurrentSession());
  stop.disabled = pending || !ownedSession;
}

window.__onGCastApiAvailable = (available) => {
  if (!available) {
    status.textContent = 'Google Cast non disponibile. Apri il controller in Chrome.';
    return;
  }
  context = cast.framework.CastContext.getInstance();
  context.setOptions({
    receiverApplicationId: appId,
    autoJoinPolicy: chrome.cast.AutoJoinPolicy.PAGE_SCOPED,
    resumeSavedSession: false,
  });
  context.addEventListener(cast.framework.CastContextEventType.SESSION_STATE_CHANGED, (event) => {
    if (pending && event.sessionState === cast.framework.SessionState.SESSION_STARTED) {
      startedSession = event.session;
    }
    if (event.sessionState === cast.framework.SessionState.SESSION_ENDED) {
      ownedSession = undefined;
      if (!pending) status.textContent = 'Sessione terminata.';
    }
    updateButtons();
  });
  status.textContent = 'Pronto a cercare un ricevitore.';
  updateButtons();
};

if (appId && /^[a-fA-F0-9]{8}$/.test(appId)) {
  const script = document.createElement('script');
  script.src = 'https://www.gstatic.com/cv/js/sender/v1/cast_sender.js?loadCastFramework=1';
  script.onerror = () => { status.textContent = 'Impossibile caricare Google Cast.'; };
  document.head.append(script);
} else {
  status.textContent = 'Aggiungi alla URL il parametro appId con l’ID del Custom Web Receiver.';
}

start.addEventListener('click', async () => {
  if (!context || pending || context.getCurrentSession()) return;
  pending = true;
  updateButtons();
  try {
    await context.requestSession();
    const session = context.getCurrentSession();
    if (!session || session !== startedSession) {
      throw new Error('Nessuna nuova sessione aperta.');
    }
    ownedSession = session;
    await requestEvent(session, { requestId: crypto.randomUUID() });
    status.textContent = ownedSession === session
      ? 'Pagina evento accettata dal ricevitore.'
      : 'Sessione terminata.';
  } catch {
    status.textContent = ownedSession
      ? 'Pagina evento senza conferma. Puoi terminare la sessione.'
      : 'Sessione Google Cast non avviata.';
  } finally {
    startedSession = undefined;
    pending = false;
    updateButtons();
  }
});

stop.addEventListener('click', () => {
  if (pending || !ownedSession || context.getCurrentSession() !== ownedSession) return;
  try {
    const session = ownedSession;
    session.endSession(true);
    if (ownedSession === session) status.textContent = 'Chiusura della sessione richiesta.';
  } catch {
    status.textContent = 'Chiusura della sessione non riuscita.';
  }
});
