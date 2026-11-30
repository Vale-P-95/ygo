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

## 9. Metriche in più e come renderle oneste

Proposta da discutere: estende il §2 e non lo sostituisce. Vale la regola del progetto: nessuna metrica guarda il nome di una carta.

### 9.1 Quattro trappole dei numeri del §2
| Trappola | Perché inganna | Correzione |
|---|---|---|
| **Durata della partita** | Più turni, più carte viste. «Win rate quando la vedi» premia le carte delle partite lunghe e punisce quelle che chiudono presto. Vale anche per «carta morta» (pescata all'ultimo turno) e per le carte avversarie (le vedi solo se l'avversario riesce a giocare). | Misura principale: **solo mano iniziale**, che il mazzo assegna a caso (è un esperimento naturale). Per le pescate: finestra fissa («entro il mio turno 2») e confronto solo tra partite arrivate a quel turno. |
| **Primo o secondo** | Cambia il valore di quasi ogni carta, e la quota di partite da primo varia tra versioni. | Ogni scarto si calcola dentro i due strati e si unisce con Mantel-Haenszel; se i due strati hanno segno opposto si mostrano separati, mai la media. |
| **Mix degli avversari** | Due versioni giocate contro meta diversi non sono confrontabili. | Win rate **standardizzato** (9.2, A2). |
| **Tanti confronti** | 40 carte × 6 metriche: con soglia al 95% escono 10-12 «scoperte» false. | Restringimento verso la media del deck (Bayes empirico) e controllo delle false scoperte (Benjamini-Hochberg al 10%) sull'elenco mostrato. |

### 9.2 Metriche nuove, in ordine di valore/fatica
Affidabilità del dato dallo schermo: ●  buona, ◐ da verificare il 2/12, ○ dubbia.

| # | Metrica | Definizione | Eventi che servono | Minimo per mostrarla | Metodo | Rischio di inganno |
|---|---|---|---|---|---|---|
| A1 | **Impatto in mano iniziale** | Win rate con la carta in mano iniziale meno win rate senza, per strato primo/secondo. Dice quanto vale rispetto alla carta media che sostituisce: è la domanda giusta per «la tolgo?». | mano iniziale, esito, primo/secondo ● | 8 partite con e 8 senza per strato; sotto, grigia | Beta-binomiale con a priori centrato sul win rate del deck (forza ≈ 10 partite); si mostra P(scarto < 0) e l'intervallo all'80% | Con 3 copie in 40 carte la vedi nel 34% delle mani: a 60 partite l'intervallo è ±25 punti. Va detto in chiaro. |
| A2 | **Win rate standardizzato** | Win rate ricalcolato su un mix fisso: 50% primo, quote degli archetipi del meta personale degli ultimi 30 giorni. | esito, primo/secondo ●, archetipo ◐ | 30 partite, 3 archetipi con ≥ 5 | Post-stratificazione con win rate per strato ristretti (modello gerarchico: gli archetipi rari tornano verso la media) | Lo strato «sconosciuto» è fatto di partite corte (9.4): va tenuto come strato, non scartato. |
| A3 | **Fortuna delle mani** | Forza media delle mani iniziali ricevute (punteggio del Combo Lab) contro quella attesa dal deck. Separa «ho perso perché ho pescato male» da «ho giocato o costruito male». | mano iniziale ● + `sample_hands`/`quick_score` in background, con cache per versione | 20 partite | Percentile di ogni mano nella distribuzione simulata; test di permutazione sulla media | Vale solo se il punteggio del motore predice le vittorie: lo controlla A4. |
| A4 | **Il motore ci azzecca?** | Win rate reale per terzile di forza della mano secondo il motore. È la taratura del Combo Lab sulle partite vere. | come A3 | 60 partite | Regressione logistica esito ~ forza + primo/secondo; si mostra la pendenza con intervallo | Pendenza piatta: il motore misura il campo finale, non la partita. È un risultato utile, non un difetto da nascondere. |
| A5 | **Brick osservati contro attesi** | Quota di mani senza starter (ruoli da `guess_roles`) contro la probabilità esatta di `ygo-stats`. | mano iniziale ● | 30 partite | Test binomiale esatto contro il valore teorico | Uno scarto forte indica più spesso un errore di riconoscimento che sfortuna: serve anche da controllo di qualità della cattura. |
| A6 | **Linea completata** | Quota delle carte chiave della linea migliore del motore, per la mano ricevuta, che compaiono davvero tra attivazioni ed evocazioni del turno 1; e dove si ferma (passo della linea, risposta avversaria o nessuna). | mano iniziale ●, attivazioni/evocazioni mie ◐, catena ◐ | 15 partite da primo con linea trovata | Quota con intervallo di Wilson; tre esiti: completata, fermata da risposta, abbandonata | «Abbandonata» può essere una linea diversa e migliore, o un evento non riconosciuto. Si chiama «diversa dal motore», non «errore». |
| A7 | **Composizione della mano per ruolo** | Win rate per numero di starter, di extender e di carte non-motore nella mano iniziale (0, 1, 2, 3+). Risponde a «quante handtrap reggo?» con molti più dati delle coppie. | mano iniziale ● | 10 partite per casella | Logistica con effetto monotòno ristretto, per strato primo/secondo | I ruoli sono stime del motore: un ruolo sbagliato sposta la casella. Si mostra accanto il ruolo usato. |
| A8 | **Copie doppie** | Win rate con 2+ copie della stessa carta in mano iniziale contro 1 sola. Sostiene «da 3 a 2». | mano iniziale ● | 8 mani con doppia (raro: spesso serve l'unione di tutte le carte a 3 copie) | Prima aggregato su tutte le carte a 3 copie, poi per carta solo se il campione c'è | Per carta singola quasi mai significativo sotto le 150 partite. |
| B1 | **Sopravvivenza per turno** | Curva: quota di partite ancora aperte a ogni turno, divisa tra chiuse da me e chiuse dall'avversario. «Perdo al turno 2-3» e «perdo alla lunga» sono debolezze diverse. | turni, esito ● | 20 partite | Kaplan-Meier a rischi concorrenti, per strato | La resa anticipata accorcia le sconfitte: il turno della resa non è il turno in cui la partita era persa. |
| B2 | **Costo di un'interruzione** | Win rate delle partite in cui il mio turno 1 riceve 0, 1, 2+ risposte; e **gioco attraverso**: quota di turni in cui, dopo la risposta, faccio ancora ≥ 2 evocazioni. | catena ◐, evocazioni ◐ | 10 partite per casella | Scarto ristretto; confronto con la tenuta prevista da `Probe`/`exposure` | Chi risponde di più gioca deck più forti: si calcola dentro l'archetipo quando il campione c'è. |
| B3 | **Punto di rottura** | A che passo del mio turno arriva la risposta (1ª, 2ª, 3ª attivazione) e su che ruolo cade (starter, extender, carta finale). | ordine degli eventi nel turno ◐ | 20 risposte subite | Distribuzione con intervalli simultanei | L'ordine degli eventi è il dato più fragile della cattura a 2-4 fotogrammi al secondo. |
| B4 | **Resa delle mie handtrap** | Per le carte di ruolo reattivo: quota di mani iniziali in cui vengono attivate; e quanto si accorcia il turno avversario dopo (evocazioni avversarie successive, contro la mediana dello stesso archetipo). | mie risposte in catena ◐, evocazioni avversarie ◐ | 12 attivazioni | Differenza di mediane con bootstrap, dentro l'archetipo | Si attiva la handtrap quando il turno è già lungo: la misura «dopo» parte da un punto scelto. Indicativa, mai usata da sola per un suggerimento. |
| B5 | **Carta morta corretta** | Carta in mano iniziale non giocata entro il mio turno 2; per i ruoli reattivi, non attivata in partite in cui l'avversario ha avuto almeno un turno. | mano iniziale ●, attivazioni ◐ | 8 mani iniziali con la carta | Quota con Wilson, confrontata con la quota media del suo ruolo | Carte posate coperte o usate come costo: se la cattura non lo vede, risultano morte a torto. |
| C1 | **Coppie in mano iniziale** | Scarto di win rate della coppia rispetto alla somma dei due effetti singoli (interazione). | mano iniziale ● | 15 mani con la coppia: sotto le 200 partite solo 2-5 coppie ci arrivano | Logistica con interazioni fortemente ristrette, a priori centrato sulla sinergia del motore (`synergy`); FDR al 10% | È la metrica che più facilmente inventa storie. Sotto soglia non si mostra nemmeno grigia. |
| C2 | **Gruppi di avversari** | Avversari raggruppati per profilo di interazione osservato (quante risposte nel mio turno, tipo da `effects.rs`) invece che per archetipo: 3-4 gruppi al posto di 25 archetipi. | carte avversarie ◐ | 40 partite | Raggruppamento gerarchico sulle carte viste (Jaccard), numero di gruppi fissato a priori | I gruppi cambiano aggiungendo partite: si ricalcolano solo a ogni versione, non a ogni partita. |
| C3 | **Deriva** | Il win rate è cambiato? Media con pesi che dimezzano ogni 30 giorni, più un allarme sul cambio di livello. | esito, data ● | 40 partite | CUSUM bayesiano sul win rate standardizzato (A2), non su quello grezzo | Meta, rango e versione cambiano insieme. L'allarme dice «è cambiato qualcosa», non cosa. |
| C4 | **Serie e stanchezza** | Win rate dopo una sconfitta e per posizione nella sessione (partite a meno di 20 minuti l'una dall'altra). | data ● | 50 partite, 10 sessioni | Test delle serie; scarto ristretto | Le serie casuali sembrano sempre significative. Si mostra solo se P > 90%. |
| D1 | **Punti vita** | Danno per turno, rimonte, turno del sorpasso. | cifre dei punti vita ○ (il piano esclude l'OCR; servirebbero modelli delle cifre) | — | — | Rimandata: in questo gioco il campo conta più dei punti vita. |
| D2 | **Dopo il side** | Game 1 contro game 2-3 (`matches.rs` lo fa già). | struttura al meglio di tre ○ | — | — | La classificata di Master Duel è a partita secca: serve solo per eventi e tornei. |

### 9.3 Un solo modello dietro le schede
A1, A2, A7, B2 e C1 sono viste dello stesso modello, da scrivere una volta in `card_impact.rs`:

`esito ~ primo/secondo + archetipo (effetto casuale) + versione (effetto casuale) + forza della mano + carta in mano iniziale (effetto casuale)`

- Logistica bayesiana con a priori stretti (deviazione 0,3-0,5 in log-odds), stimata con l'approssimazione di Laplace: niente dipendenze pesanti, millisecondi per 200 partite.
- Gli effetti casuali danno il restringimento: una carta vista 4 volte resta vicina a zero, una vista 40 volte si muove.
- L'a priori dell'effetto di una carta si può centrare sul valore del motore (`card_values`). Va dichiarato nella scheda, e si mostra anche la stima con a priori neutro: così «pratica e motore si confermano» resta un confronto vero e non un numero che contiene già la risposta.
- Per ogni effetto si mostra P(effetto > 0) e l'intervallo all'80%, non una stella di significatività. Guardare i numeri dopo ogni partita non falsa una probabilità a posteriori; falsa invece un test ripetuto.
- Sotto le 30 partite il modello non parte: restano solo i conteggi con Wilson, come oggi.

### 9.4 Dati mancanti: non sono a caso
- **Archetipo sconosciuto.** Capita quando l'avversario mostra poche carte, cioè nelle partite corte: vittorie rapide da primo, o rese. Lo strato «sconosciuto» ha un win rate suo e si mostra sempre, con la sua quota.
- **Carte avversarie.** «Il tuo win rate quando compare» del §2 misura soprattutto «l'avversario è riuscito a giocare». Si calcola solo dentro l'archetipo e per carte viste entro il suo primo turno; le altre restano in elenco con la sola frequenza.
- **Partite «da controllare».** Ogni scheda si calcola con e senza: se la conclusione cambia, lo dice.
- **Lancio della moneta.** Quota di partite da primo contro il 50% (dove la scelta è dell'avversario si separa): controllo gratuito che il riconoscimento di primo/secondo non sbagli in modo sistematico.

### 9.5 Suggerimenti: tre livelli dichiarati
| Livello | Condizione | Come appare |
|---|---|---|
| **Confermato** | P ≥ 90% nel modello, segno uguale da primo e da secondo (o dichiarato per uno solo), motore d'accordo, regge senza le partite «da controllare» | suggerimento con il numero di partite e l'intervallo |
| **Indizio** | P tra 75% e 90%, oppure pratica e motore in disaccordo | «da tenere d'occhio», con quante partite mancano per decidere (`compare` di `matches.rs`) |
| **Rumore** | tutto il resto | non compare tra i suggerimenti; il numero resta visibile, grigio |

- Un taglio si propone solo con il sostituto: «togli X» da solo non dice nulla, perché A1 misura X contro la carta media del deck.
- Nell'elenco dei suggerimenti si controlla la quota attesa di falsi (10%) e la scheda la scrive: «su 5 suggerimenti, in media mezzo è un caso».
- «Quando cambiare» del §4 usa il win rate standardizzato (A2), altrimenti premia la versione che ha incontrato gli avversari più facili.
- Le tech sul meta personale usano quote lisciate: Dirichlet con a priori dalle quote di Master Duel Meta, forza ≈ 20 partite. Con 30 partite il meta personale è per metà rumore.

### 9.6 Cosa cambia nelle fasi
- **F1:** `match_events` tiene anche l'ordine dell'evento dentro il turno e, per la mano iniziale, il numero di copie. Senza l'ordine B3 e A6 non si possono calcolare dopo. La fixture sintetica di 40 partite va generata con un effetto noto di una carta, per controllare che A1 lo ritrovi e che il win rate grezzo «vista/non vista» sbagli.
- **F0 (2/12):** misurare a parte l'affidabilità di tre dati: ordine degli eventi nel turno, risposte in catena, carte posate coperte. Decidono la sorte di B2-B5.
- **Ordine consigliato:** A1, A2, A5 in F1 (solo mano iniziale ed esito, i dati più solidi); A3, A4, A6, A7 in F6 (serve il motore in background, con cache); B dopo F0; C dopo le prime 100 partite vere.
