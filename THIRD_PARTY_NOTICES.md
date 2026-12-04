# Dipendenze di terze parti

Il workspace usa mdns-sd (MIT OR Apache-2.0), serde e serde_json (MIT OR Apache-2.0). Le versioni dirette e transitive risolte sono in `Cargo.lock`. Prima di distribuire binari va completato l’inventario SPDX, con i testi di licenza, le attribuzioni applicabili e la SBOM.

La sonda DLNA integra ureq, roxmltree e url, ciascuno con licenza MIT OR Apache-2.0. Le versioni e l’utilizzo sono descritti nel [rapporto AVTransport](docs/spikes/003-dlna-avtransport.md).

La CLI usa [ctrlc 3.5.1](https://github.com/Detegr/rust-ctrlc/tree/c619fb2dd196228b193cb2f2762baac51f97c1d9) (MIT OR Apache-2.0) per gestire Ctrl+C durante la riproduzione DLNA.

Il provider Google Cast usa [rustls](https://github.com/rustls/rustls) (Apache-2.0 OR ISC OR MIT, con il backend crittografico ring) per TLS e [Prost](https://github.com/tokio-rs/prost) (Apache-2.0) per i messaggi Protobuf. La struttura dei frame Cast v2 segue la [definizione Chromium](https://chromium.googlesource.com/chromium/src/+/main/components/media_router/common/providers/cast/channel/proto/cast_channel.proto).

I test Google Cast usano [rcgen](https://github.com/rustls/rcgen) (MIT OR Apache-2.0) per generare il certificato del ricevitore simulato.

Il binding Node.js ed Electron usa [NAPI‑RS](https://github.com/napi-rs/napi-rs) (MIT), con il runtime Tokio (MIT) per spostare le operazioni di rete fuori dal thread JavaScript.

Il crate `cast-stream` usa [ring](https://github.com/briansmith/ring) (Apache-2.0 AND ISC) per generare il percorso casuale del flusso. Muxer MPEG‑TS, playlist HLS e server HTTP sono scritti nel progetto, senza dipendenze aggiuntive.

Il provider Cast Streaming usa [aes](https://github.com/RustCrypto/block-ciphers) e [ctr](https://github.com/RustCrypto/block-modes) di RustCrypto (MIT OR Apache-2.0) per cifrare i frame in AES‑128‑CTR come previsto dal protocollo.

Il protocollo Cast Streaming (OFFER/ANSWER, intestazione RTP Cast, cifratura dei frame, feedback RTCP) è stato implementato prendendo come riferimento il comportamento della libreria [Open Screen](https://chromium.googlesource.com/openscreen/) di Chromium (BSD-3-Clause). Nessun file di Open Screen è incluso nel repository.

Fra le dipendenze transitive (`cargo metadata`) compaiono anche licenze diverse da MIT/Apache-2.0 che vanno riportate nella distribuzione dei binari: Unicode-3.0 (componenti ICU usati da `url`), BSD-3-Clause (`subtle`), ISC (`rustls-webpki`, `untrusted`, `libloading`), MIT OR BSD-3-Clause (`if-addrs`), Zlib OR Apache-2.0 OR MIT (`dispatch2`) e Unlicense OR MIT (`memchr`). Sono tutte licenze permissive, compatibili con la licenza MIT del progetto.

Il provider AirPlay (`cast-airplay`) usa solo la libreria standard e `ring` per l'identificativo di sessione; segue l'API HTTP pubblica di AirPlay per i video da URL.
