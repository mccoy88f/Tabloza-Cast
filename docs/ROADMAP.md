# Roadmap

- **M0 · Ricerca, avviata** — completare audit transitive e sicurezza, confermare copyright e condurre gli spike su Cast, DLNA e AirPlay.
- **M1 · Core, avviato** — estendere lo snapshot SSDP, implementare discovery continuativa con scadenza TTL verificata, selezione interfacce e supporto IPv6. Definire registry e session manager con test di cancellazione, timeout e stop idempotente.
- **M2 · Media** — implementare Cast e DLNA dopo gli spike, con controlli e server media locale.
- **M3–M5 · Percorso Companion** — validare addon Node-API e SDK Electron, poi trasmettere una pagina evento attraverso Custom Web Receiver o acquisizione dedicata.
- **M6–M10 · Estensioni e rilascio** — estendere a Tauri, WebRTC, AirPlay e mobile secondo gli esiti hardware e completare audit, packaging e matrice supportata.

Dettaglio di M2 (server media locale) e M3–M5 (trasmissione audio/video): [piano-trasmissione.md](piano-trasmissione.md).
