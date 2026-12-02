# Ricognizione iniziale di dipendenze e ricevitori

| Candidato | Revisione e licenza osservate | Decisione iniziale |
| --- | --- | --- |
| [mdns-sd](https://github.com/keepsimple1/mdns-sd/tree/0328e7387b9111441bd9f7cafdba068e425f791f) | 0.22.1, Apache-2.0 OR MIT | Integrato con feature predefinite disabilitate. Verificate le API browse, risoluzione, rimozione e shutdown. |
| [ssdp-client](https://github.com/jakobhellermann/ssdp-client/tree/f143d091225064c78cb362339cb6a5d6fead3589) | 2.1.0, MIT OR Apache-2.0 | In sospeso. L’API non restituisce l’IP sorgente e su Windows individua l’interfaccia tramite una route verso un IP pubblico. Valutare un’opzione con binding esplicito e accesso al mittente. |
| [rupnp](https://github.com/jakobhellermann/rupnp/tree/00ec066e75f95a0874aaef238baebb643b354f83) | 3.0.0, MIT OR Apache-2.0 | Candidato AVTransport. Verificare che il recupero dei descrittori e dei servizi possa applicare policy LAN, timeout e limiti XML. |
| [rust-cast](https://github.com/azasypkin/rust-cast/tree/5f387e837ba06534f68bcf33681bfdb0ab113be8) | HEAD dichiara 0.22.0, MIT | Confrontare API media, heartbeat e autenticazione con oxicast. Verificare separatamente il tag effettivamente pubblicato. |
| [oxicast](https://github.com/denniskribl/oxicast/tree/f547a11640cd5b79be3732ad9eb9402481c2549a) | 0.0.5, MIT OR Apache-2.0 | Candidato asincrono per media. Verificare TLS, lifecycle dei task, avvio receiver e compatibilità fisica. |
| [chromiacast](https://github.com/pronkproject/chromiacast/tree/65a398c7fe1b0b65c5fe9e3455f047eae5b50631) | 0.3.1, MIT nel manifest | Candidato streaming RTP/RTCP per uno spike successivo. Verificare autenticazione, provenienza e feature richieste. |
| [pyatv](https://github.com/postlund/pyatv/tree/b277a4c8222ecdcbaab8a24e3e713ca44765adb4) | 0.18.0, MIT | Candidato per ricerca AirPlay. Provare pairing, audio e URL video separatamente. Valutare packaging Python e dipendenze prima di un’integrazione. |
| [OpenPlay](https://github.com/Developer1010x/openplay/tree/9d515f057cca31f0b1a57a153c84199e26c66a74) | GPL-3.0 nel file LICENSE | Escluso dal bundle predefinito secondo il piano. |

L’inventario delle dipendenze effettivamente risolte è in `Cargo.lock`. Audit vulnerabilità, licenze transitive, misure dei bundle e validazione sulle piattaforme target restano aperti.

## Prove fisiche da eseguire

Per Google Cast e DLNA, usare un ricevitore di ciascun tipo con un URL di prova non protetto, riprodurre dieci minuti e ripetere lo stop della sola sessione di prova. Per AirPlay, registrare distintamente l’esito di pairing, audio, URL video e mirroring. Per ogni prova annotare commit, host e architettura, modello, firmware, rete, durata, audio ed esito. Lo stato iniziale di questi spike è `not-tested`.

## Implementazione SSDP iniziale

La ricerca MediaRenderer usa UDP standard con TTL multicast 1 e legge il mittente con `recv_from`. Questo permette di verificare che l’host IPv4 dichiarato coincida con quello della risposta prima di mostrare l’endpoint. L’implementazione non scarica il descrittore. La prova UDP riproducibile con `cargo test --locked -p cast-discovery` usa un risponditore locale e controlla la deduplicazione. La ricerca multicast e la riproduzione richiedono un test su hardware.
