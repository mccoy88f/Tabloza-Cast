# ADR 001 · Core Rust e integrazione host

**Stato** — adottata per il primo incremento, packaging da validare.

Il core Rust contiene modelli, errori e in seguito pianificazione e sessioni. La discovery è un crate separato, consumato dalla CLI e in futuro dai binding. Electron conserva il controllo di finestre, acquisizione e permessi. I provider incapsulano la comunicazione con i singoli ricevitori.

Per Electron il percorso previsto è un addon Node-API nel main process, con SDK TypeScript e bridge IPC limitato. Questo mantiene il ciclo di vita sotto il controllo dell’host e permette di confezionare i binari per architettura. Il sidecar su stdio resta un’opzione da valutare se i test di ABI, firma, ASAR o isolamento mostrano un limite concreto. Tauri e mobile possono condividere il core attraverso binding propri.

Il repository GitHub aveva il solo README prima di questo incremento. Il workspace contiene i crate con responsabilità già esercitate dalla CLI. Il codice di rete riutilizza mdns-sd e tratta gli annunci come dati non autenticati.
