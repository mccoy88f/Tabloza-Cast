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

Hardware `not-tested`. Restano da implementare il caricamento media e il controllo della sessione.
