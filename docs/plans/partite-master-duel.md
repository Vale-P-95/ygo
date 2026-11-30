# Partite di Master Duel registrate da sole (30/11/2026)

Proposta di Valerio del 30/11. L'utente gioca su Master Duel con un deck e DuelForge registra le partite da solo. A mano si sceglie solo il deck. Dalle partite DuelForge ricava il win rate, le statistiche per carta, la cronologia del deck e i suggerimenti. Il thread del progetto è «Analizzare le partite di Master Duel in automatico».

## Decisione
1. **Cattura passiva della finestra.** DuelForge si accorge che `masterduel.exe` è aperto e cattura la finestra come fa OBS. Il gioco non si tocca: niente memoria, file, rete o clic.
2. **Riconoscimento locale.** Le illustrazioni si confrontano con quelle che DuelForge ha già in `data/`. Niente OCR e nessuna immagine esce dal PC.
3. **Scartati:**
   - lettura della memoria o dei replay: rischio di ban (termini di Konami) e rotture a ogni aggiornamento;
   - inserimento manuale: Valerio non lo vuole;
   - modello di visione in rete: costa e manda fuori gli screenshot. Resta una riserva facoltativa per le carte non riconosciute.
4. **Le partite riconosciute entrano nel registro che c'è già** (`matchlog.rs`, scheda «Registro partite» del Laboratorio), con gli eventi della partita in più. Le statistiche di oggi (Wilson, Bayes, versioni, matchup) restano valide.
5. **Prima la prova, poi il codice del riconoscimento** (mercoledì 2/12, §6). Le parti che non dipendono dal riconoscimento (eventi, statistiche, pagina con dati finti) possono partire subito.

## 1. Cosa si vede sullo schermo e cosa se ne ricava
| Segnale sullo schermo (da verificare il 2/12) | Dato |
|---|---|
| Schermata di caricamento del duello, campo vuoto | inizio partita, ora |
| Lancio della moneta, scelta «primo/secondo», indicatore del turno | primo o secondo, numero di turni |
| Mano in basso al primo turno | mano iniziale (solo le tue carte) |
| Carta mostrata in grande all'attivazione, evocazione con animazione | carta usata, da chi, in che turno |
| Catena: la carta avversaria attivata subito dopo la tua | interruzione subita (e quale carta l'ha subita) |
| Banner di vittoria o sconfitta | esito |
| Pescata di inizio turno (carta nuova nella mano) | carte viste |

Riconoscere le tue carte è facile: le candidate sono le circa 60 del deck scelto. Per l'avversario si confronta con tutto il database, e l'archetipo si deduce dalle carte viste confrontandole con le liste del meta che `meta.rs` già scarica.

## 2. Metriche
Si mostrano tutte con l'intervallo di confidenza. Una metrica con meno di 10 partite utili si vede grigia, con la scritta «servono altre partite».

**Deck e versioni** (in gran parte esistono già):
- win rate totale, da primo e da secondo;
- win rate per archetipo avversario e per versione del deck;
- andamento nel tempo;
- durata in turni delle vittorie e delle sconfitte.

**Le tue carte:**
- *Vista*: quota di partite in cui la carta è in mano iniziale o pescata.
- *Giocata*: quota di partite in cui la carta è attivata o evocata.
- *Più vincenti*: win rate quando la vedi contro quando non la vedi. Lo scarto è «quanto vale averla»; si usa la stessa misura degli strumenti per i giochi di carte digitali.
- *Win rate in mano iniziale*, separato da primo e da secondo.
- *Carta morta*: vista ma mai giocata.
- *Interruzioni subite*: quote di attivazioni con risposta avversaria in catena, e quali carte gliele fanno.
- *Mai viste*, per capire quante partite servono ancora.

**Le carte dell'avversario:**
- frequenza;
- il tuo win rate quando compare;
- quali tue carte interrompe e in che turno («le carte che fanno più male»).

**Meta personale:** gli archetipi che incontri tu, con le quote, al posto di quelli di Master Duel Meta.

## 3. Cronologia del deck
- Ogni deck ha la sua linea del tempo: le versioni (già riconosciute dall'impronta della lista) con le carte entrate e uscite, le partite di ogni versione e il win rate con l'intervallo.
- Il confronto tra due versioni usa `compare` di `matches.rs`: la probabilità che la nuova sia migliore e quante partite servono per saperlo.
- Ogni partita si apre e mostra i suoi eventi turno per turno.

## 4. Suggerimenti
Nessuna regola per nome di carta. Ogni suggerimento si fa solo quando l'intervallo lo regge, e dice su quante partite poggia.
- **Punti forti e deboli:**
  - matchup sopra o sotto il tuo win rate medio;
  - primo contro secondo;
  - tipi di interruzione che ti fermano (negazione, distruzione, bandire; per dati, da `effects.rs`).
- **Carte da togliere:** scarto vista/non vista negativo, alta quota di carta morta, e un valore basso anche per il motore (`card_values`, ruoli). Pratica e motore si confermano a vicenda; quando non sono d'accordo, la scheda lo dice.
- **Carte da mettere:**
  - la tabella delle tech (`tech_table`) girata sul **meta personale**, contro gli archetipi che incontri davvero;
  - le carte che più spesso fermano le tue linee indicano quali risposte cercare (es. contro le negazioni sui mostri, carte che le scavalcano), sempre lette per dati e non per nome.
- **Quando cambiare:** quando una versione nuova ha meno del 30% di probabilità di essere migliore dopo N partite.

## 5. Architettura
- **Cattura** (solo Windows): crate `windows-capture` (Windows Graphics Capture).
  - DuelForge controlla ogni 5 s se c'è il processo. Durante il duello cattura 2-4 fotogrammi al secondo, ridotti, tenuti in memoria e non salvati.
  - Sul disco si salvano solo gli eventi; i fotogrammi solo se si accende l'opzione di debug.
  - Il riconoscimento gira in un thread a parte, a bassa priorità.
- **Riconoscimento** (nuovo crate `ygo-vision`, senza dipendenze dal motore):
  - una macchina a stati delle schermate (menu, duello, fine) con modelli degli elementi dell'interfaccia;
  - le carte si riconoscono dal ritaglio dell'illustrazione, con un hash percettivo, contro un indice costruito una volta dalle immagini ritagliate di YGOPRODeck (le immagini si scaricano una volta sola, come in `images.rs`).
  - I fotogrammi di Master Duel sono immagini Konami: non si committano. I test usano solo gli hash e gli eventi attesi, mentre i fotogrammi restano sul PC di Valerio.
- **Dati:**
  - una tabella `match_events` accanto al registro (partita, ordine, turno, lato, carta, tipo, confidenza);
  - `MatchEntry` riceve `source` (`manual` | `auto`) e la mano iniziale.
- **Statistiche:** nuovo `card_impact.rs` in `ygo-stats`.
- **CLI:** `match-stats --deck <id>` per verificare i numeri senza l'app.
- **Interfaccia:** voce «Partite» nella barra laterale con tre schede:
  - *Cattura*: stato, deck scelto, ultima partita;
  - *Cronologia*;
  - *Analisi*: carte, avversari, suggerimenti.
  - Il «Registro partite» del Laboratorio rimanda lì.
- Il contratto `lib.rs` ↔ `api.ts` (file caldi) cambia una volta, nella PR F1.

## 6. Fasi
| | Cosa | Dipende da | Modello |
|---|---|---|---|
| F0 | Prova di fattibilità, mercoledì 2/12. Uno script fuori dall'app, sul PC di Valerio, aspetta Master Duel e salva i fotogrammi di 3-5 partite. Poi si misura il riconoscimento. Si passa se esito e primo/secondo sono giusti in tutte le partite, le tue carte riconosciute almeno al 95% e quelle avversarie almeno all'85%. | — | Opus 5.5 alto |
| F1 | Eventi e statistiche per carta: `match_events`, `card_impact.rs`, `match-stats`, contratto, fixture sintetiche | — | Sonnet 5.5 medio |
| F2 | Mockup della pagina «Partite», sistema di design DuelForge, 1280×800, due temi | — | Claude Design |
| F3 | Pagina «Partite» sul backend finto | F1, F2 | Sonnet 5.5 medio |
| F4 | `ygo-vision`: riconoscimento sui fotogrammi registrati, da riga di comando | F0 | Opus 5.5 alto |
| F5 | Cattura automatica nell'app: processo, finestra, impostazioni (privacy, debug) | F4 | Opus 5.5 alto |
| F6 | Suggerimenti: punti forti e deboli, togliere e mettere, meta personale nella tabella delle tech | F1, F5 | Opus 5.5 alto |

F1 e F2 possono partire subito. Se F0 fallisce sull'avversario, F4 riconosce solo le tue carte e l'esito, e le metriche sull'avversario si spostano su una fase successiva.

## 7. Brief di F1
```
Compito: il registro partite tiene gli eventi di ogni partita e calcola le statistiche per carta (vista, giocata, win rate vista/non vista, carta morta, interruzioni subite, carte avversarie).
Perché: docs/plans/partite-master-duel.md §2 e §5
Branch: claude/partite-eventi, da main
File da toccare: crates/ygo-data/src/matchlog.rs, crates/ygo-stats/src/card_impact.rs (nuovo), crates/ygo-cli (match-stats), apps/desktop/src-tauri/src/lib.rs, apps/desktop/src/lib/api.ts, mock.ts, fixture; lock in TASKS.md (file caldi)
Da leggere: docs/STATO.md riga Laboratorio, questo piano §2 e §5, crates/ygo-stats/src/matches.rs
Verifica: cargo fmt/clippy/test sui crate toccati; duelforge-cli match-stats su una fixture sintetica di 40 partite con valori calcolati a mano; pnpm typecheck
Criterio di accettazione: i numeri della fixture tornano esatti; vecchi registri si aprono senza perdite (migrazione)
PR: template; tabella dei numeri attesi contro ottenuti
Modello: Sonnet 5.5, effort medio
Quando hai finito: TASKS.md aggiornato, PR aperta, fermati.
```

## 8. Rischi
- **Interfaccia di Master Duel:** un aggiornamento grafico può rompere i modelli delle schermate. I modelli stanno in un file di dati, non nel codice, e una partita con confidenza bassa si segna «da controllare» invece di sporcare le statistiche.
- **Lingua del gioco e risoluzione:** si prova mercoledì con le impostazioni di Valerio. Le illustrazioni non dipendono dalla lingua, i banner sì.
- **Campioni piccoli:** con 30 partite quasi nessuna statistica per carta è significativa. Per questo valgono gli intervalli e le scritte grigie del §2, e i suggerimenti incrociano sempre i dati del motore.
- **Termini di Konami:** catturare lo schermo equivale a registrare un video. DuelForge non legge e non scrive nulla del gioco, non clicca e non mette sovrapposizioni.
