# Sonda DLNA AVTransport

La CLI usa il campo `description_url` di un risultato SSDP selezionato esplicitamente dall’operatore. Legge il descrittore, cerca AVTransport su un MediaRenderer e invia `GetTransportInfo` all’istanza 0. I risultati contengono stato, stato di trasporto e velocità. Nessuna azione muta la riproduzione.

La sonda accetta solo HTTP su IPv4 privato, link-local o loopback. Risolve `controlURL` rispetto al descrittore o a `URLBase`, verifica che schema, host e porta rimangano quelli selezionati e disabilita proxy e redirect. Ogni richiesta ha un limite di 3 secondi. Il client accetta fino a 16 KiB di header e 256 KiB di XML. Il parser disabilita DTD e limita il numero di nodi.

| Dipendenza | Versione e licenza | Utilizzo |
| --- | --- | --- |
| [ureq](https://github.com/algesten/ureq/tree/428bba83ae6a48be65bdf133137af60a28fbc2e2) | 3.1.4, MIT OR Apache-2.0 | Client HTTP con timeout e controlli sulla risposta. Feature predefinite disabilitate. |
| [roxmltree](https://github.com/RazrFalcon/roxmltree/tree/67644e16f43c34cadc9e163163dd1aaf7ebe205e) | 0.21.1, MIT OR Apache-2.0 | Lettura XML e corrispondenza dei namespace. |
| [url](https://crates.io/crates/url/2.5.7) | 2.5.7, MIT OR Apache-2.0 | Risoluzione URL relativi e confronto dell’origine HTTP. |

Le dipendenze transitive effettive sono in `Cargo.lock`. Per questa sonda, rupnp non è stato integrato perché carica il descrittore e costruisce il client HTTP internamente. La selezione delle dipendenze va rivalutata quando il provider dovrà gestire azioni ulteriori.

## Riproduzione della verifica

```sh
cargo test --locked -p cast-dlna
```

I test usano un server HTTP locale per verificare lettura del descrittore, risoluzione di un percorso relativo, richiesta SOAP, rifiuto di un’origine diversa e mancato inseguimento di un redirect. Per la verifica fisica, eseguire `unycast discover --json --protocol dlna`, selezionare un ricevitore e passare il relativo `description_url` a `unycast dlna probe URL --json`. Provare il comando con il ricevitore fermo e durante una riproduzione avviata direttamente dalla TV.

Hardware `not-tested`.

## Riproduzione sperimentale

Il comando `unycast dlna play URL_DESCRITTORE URL_MEDIA --duration 600 --json` legge `GetTransportInfo` e carica il media se lo stato è `STOPPED` o `NO_MEDIA_PRESENT`. Verifica il valore di `CurrentURI` prima di inviare `Play` e di nuovo prima di un eventuale `Stop`. La libreria conserva l’esito di uno stop riuscito per rendere idempotente una seconda richiesta. Se il ricevitore è già inattivo o riporta un URL diverso, il comando di stop viene omesso.

AVTransport 0 è condiviso. Un altro controller può cambiare contenuto tra verifica e comando, oppure usare lo stesso URL. Eseguire la prova su un ricevitore dedicato. Ctrl+C avvia lo stesso controllo dello stop a tempo. Se arriva mentre una richiesta di avvio è in corso, viene gestito quando quell’operazione termina. Una chiusura forzata del processo può lasciare la riproduzione attiva. Per inviare DIDL-Lite, aggiungere `--mime video/mp4` prima di `--json`. Il tipo deve corrispondere al media servito. La CLI pubblica la classe UPnP e il tipo MIME nei metadati, senza dichiarare profili DLNA o codec. Omettendo `--mime`, i metadati restano vuoti.

Per il test fisico, usare un MP4 accessibile dalla LAN e osservare avvio e riproduzione per dieci minuti, poi controllare esito e stato della TV. Ripetere con e senza metadati, con uno stop anticipato tramite Ctrl+C, con il ricevitore occupato e con un cambio sorgente prima dell’arresto pianificato. Registrare modello, firmware, codec ed esito. Lo stato resta `not-tested` finché queste prove non vengono eseguite.
