# Dipendenze di terze parti

Il workspace usa mdns-sd (MIT OR Apache-2.0), serde e serde_json (MIT OR Apache-2.0). Le versioni dirette e transitive risolte sono in `Cargo.lock`. Prima di distribuire binari va completato l’inventario SPDX, con i testi di licenza, le attribuzioni applicabili e la SBOM.

La sonda DLNA integra ureq, roxmltree e url, ciascuno con licenza MIT OR Apache-2.0. Le versioni e l’utilizzo sono descritti nel [rapporto AVTransport](docs/spikes/003-dlna-avtransport.md).

La CLI usa [ctrlc 3.5.1](https://github.com/Detegr/rust-ctrlc/tree/c619fb2dd196228b193cb2f2762baac51f97c1d9) (MIT OR Apache-2.0) per gestire Ctrl+C durante la riproduzione DLNA.
