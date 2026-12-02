# Prototipo di pagina evento su Google Cast

Il controller usa il Web Sender ufficiale in Chrome. Il ricevitore usa il Custom Web Receiver SDK di Google e apre la pagina demo inclusa nel repository in un iframe sandbox. Il messaggio contiene un identificatore evento fisso e un identificatore richiesta. Il ricevitore conferma l’accettazione al solo mittente della richiesta. La conferma attesta che il comando è stato accettato e l’apertura avviata.

## Prova locale del contratto

```sh
node --test examples/web-cast/session.test.mjs examples/web-cast/sender.test.mjs
```

I test utilizzano un canale in memoria. Coprono apertura della pagina demo, rifiuto di eventi sconosciuti, correlazione, timeout e pulizia dei listener dopo errore.

## Prova su ricevitore fisico

1. Servire la radice del repository via HTTPS su un host raggiungibile da Chrome e dal dispositivo Cast. Il server deve servire i moduli `.mjs` con MIME JavaScript.
2. Registrare un Custom Web Receiver nella Google Cast Developer Console con URL `https://<host>/receivers/google-cast/index.html`. Abilitare al test il dispositivo Cast secondo la procedura di Google.
3. Aprire `https://<host>/examples/web-cast/index.html?appId=<ID>` in Chrome sulla stessa LAN. Selezionare il ricevitore e controllare che la TV mostri «Serata Tabloza» mentre Chrome conserva il controller.
4. Selezionare «Termina trasmissione», controllare lo stato della TV e del controller, poi ripetere il ciclo. Registrare modello, firmware, Chrome, rete ed esito.

Riferimenti ufficiali: [Custom Web Receiver](https://developers.google.com/cast/docs/web_receiver), [Web Sender](https://developers.google.com/cast/docs/web_sender/integrate), [registrazione](https://developers.google.com/cast/docs/registration).

La prova fisica richiede App ID, hosting HTTPS e un dispositivo abilitato. In questo incremento il percorso è sperimentale e l’adapter Electron resta da implementare. L’App ID si passa a runtime.
