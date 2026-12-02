# Stato del progetto

**2 dicembre 2026 · Primo incremento M0–M1**

| Area | Stato | Evidenza |
| --- | --- | --- |
| Core Rust | Iniziale | Modelli di dispositivo, endpoint e capacità, con errori tipizzati per la discovery. |
| Discovery Google Cast | Implementata, hardware `not-tested` | Snapshot mDNS IPv4 con durata fissa nella CLI, raccolta endpoint e gestione rimozione. Tre test su dati ed eventi simulati. |
| SSDP / DLNA | Discovery, sonda e riproduzione sperimentale implementate, hardware `not-tested` | Test UDP e SOAP su loopback, inclusi avvio, metadati DIDL-Lite, stop idempotente e cambio sorgente. |
| Casting e sessioni | Parziale | Media DLNA sperimentale e prototipo pagina evento Chrome. AirPlay, integrazione Electron e session manager comuni restano aperti. |

Verifica locale su Linux x86_64 con Rust 1.91.1. Formattazione, Clippy, build con lockfile e tre test passati. La CLI ha chiuso correttamente la finestra di ricerca e prodotto un array JSON vuoto nel cloud. La scadenza TTL sulla rete reale e il supporto su Windows, macOS e TV restano da verificare.

Il repository GitHub esistente è `mccoy88f/Tabloza-UnyCast`. La licenza MIT è proposta e resta da confermare il titolare per l’avviso di copyright.

## Prototipo pagina evento

Il repository contiene un sender Chrome e un Custom Web Receiver con una pagina evento demo isolata. I test del contratto usano un canale simulato. Il percorso su TV e l’arresto di una sessione reale restano `not-tested`, in attesa di App ID, hosting e ricevitore fisico. Electron resta da integrare.

Verificati tre test Rust e cinque test JavaScript, incluso lo stop della sola sessione avviata dal controller simulato.

## Build release e discovery SSDP

Su Linux x86_64 sono passati formattazione, Clippy, sei test Rust e cinque test JavaScript. La build release con lockfile ha prodotto la CLI `unycast`. Lo smoke test mDNS e SSDP ha restituito due array JSON vuoti nell’ambiente cloud. La prova UDP automatica usa un ricevitore simulato su loopback.

## Media DLNA sperimentale

Su Linux x86_64 sono passati formattazione, Clippy, 15 test Rust e 5 JavaScript. La build release ha eseguito il ciclo a tempo su un ricevitore HTTP/SOAP simulato e ha restituito `"stopped"`. La prova di riproduzione su un ricevitore fisico resta aperta.

## Metadati DLNA e stop anticipato

Su Linux x86_64 sono passati formattazione, Clippy, 17 test Rust e 5 JavaScript. La build release ha inviato DIDL-Lite a un ricevitore simulato e ha restituito `"stopped"` prima della scadenza dopo SIGINT. La gestione del tasto Ctrl+C su Windows e la riproduzione su una TV fisica restano da verificare.
