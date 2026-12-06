// Rapporto sui problemi trovati nel codice di rsedit.
//
// Separato dai due manuali di architettura di proposito: i manuali spiegano
// come il codice funziona, questo elenca dove non funziona come dovrebbe.
//
// Ogni problema e' un elemento della tabella `problemi` qui sotto: il
// riepilogo iniziale, le schede dettagliate e l'appendice delle schede
// risolte sono generati dallo stesso dato, cosi' non possono raccontare due
// storie diverse. Per aggiungerne uno basta un nuovo elemento con gli stessi
// campi e `stato: "aperto"`. Quando il problema viene corretto, l'elemento
// passa a `stato: "risolto"`, con il commit che lo risolve in `commit`, e
// tiene solo identificativo, gravita' e titolo: il resto della storia sta
// nel messaggio di quel commit.
//
// I problemi dell'interprete, le aree LET e INT, sono nel rapporto del
// repository risp.

#import "style.typ": *

#show: preamble.with(
  title: [rsedit — Rapporto sui problemi del codice],
  subtitle: [Le schede dell'analisi della revisione `08a853d`, verificate sulla revisione `3d846f1`],
)

#set text(lang: "it")

// ---------------------------------------------------------------------------
// Gravità e schede
// ---------------------------------------------------------------------------

#let colore-gravita = (
  alta: rgb("#b3261e"),
  media: rgb("#a35c00"),
  bassa: rgb("#5f6368"),
)

#let ordine-gravita = (alta: 0, media: 1, bassa: 2)

#let etichetta-gravita(g) = box(
  fill: colore-gravita.at(g).lighten(88%),
  stroke: 0.5pt + colore-gravita.at(g),
  inset: (x: 4pt, y: 1.5pt),
  outset: (y: 1pt),
  radius: 2pt,
)[#text(size: 7.5pt, weight: "bold", fill: colore-gravita.at(g))[#upper(g)]]

#let etichetta-verifica(v) = if v {
  text(size: 8pt, fill: accent)[verificato]
} else {
  text(size: 8pt, fill: dim)[dal codice]
}

// Codice in linea a dimensione relativa, per i testi piu' piccoli del corpo
// (le schede e il riepilogo): la regola generale lo fissa a 9 punti, che in
// un testo a 8,5 punti lo farebbero sembrare piu' grande delle parole intorno.
#let codice-relativo(body) = {
  show raw.where(block: false): it => box(
    fill: paper,
    inset: (x: 2pt, y: 0pt),
    outset: (y: 2pt),
    radius: 2pt,
    text(font: "DejaVu Sans Mono", size: 0.94em, it.text),
  )
  body
}

// Una voce della scheda: un'etichetta in grassetto e il suo testo.
#let voce(nome, corpo) = if corpo != none {
  block(above: 0.75em, below: 0.4em)[*#nome.* #corpo]
}

// La scheda di un problema aperto. Il titolo e' un'intestazione di terzo
// livello con l'identificativo come etichetta, cosi' il riepilogo puo'
// collegarvisi.
#let scheda(p) = {
  [#heading(level: 3, outlined: false, numbering: none)[#p.id — #p.titolo] #label(p.id)]
  block(
    width: 100%,
    breakable: false,
    inset: (x: 8pt, y: 6pt),
    radius: 3pt,
    fill: paper,
    stroke: (left: 2.5pt + colore-gravita.at(p.gravita)),
  )[
    #set text(size: 9pt)
    #set par(justify: false)
    #show: codice-relativo
    #grid(
      columns: (auto, 1fr),
      column-gutter: 8pt,
      row-gutter: 5pt,
      [*Gravità*], [#etichetta-gravita(p.gravita)],
      [*Dove*], [#p.dove],
      [*Verifica*], [#p.verifica],
    )
  ]
  voce("Cosa succede", p.cosa)
  if p.at("riproduzione", default: none) != none {
    block(above: 0.75em, below: 0.3em)[*Come riprodurlo.*]
    p.riproduzione
  }
  voce("Effetto", p.at("effetto", default: none))
  voce("Correzione proposta", p.at("correzione", default: none))
}

// Le aree, nell'ordine in cui compaiono. La sigla e' il prefisso degli
// identificativi.
#let aree = (
  (sigla: "BUF", nome: [Buffer, modifiche e annullamento]),
  (sigla: "CMD", nome: [Tastiera, comandi e primitive dell'editor]),
  (sigla: "MIN", nome: [Minibuffer]),
  (sigla: "FIL", nome: [File e salvataggio]),
  (sigla: "AVV", nome: [Avvio, configurazione e registro]),
  (sigla: "BKG", nome: [Lavoro in background]),
  (sigla: "SIN", nome: [Modi, sintassi e colorazione]),
  (sigla: "RIC", nome: [Ricerca, sostituzione e liste di risultati]),
  (sigla: "SHL", nome: [Comandi di shell]),
  (sigla: "TUI", nome: [Disegno e terminale]),
  (sigla: "GUI", nome: [La finestra grafica]),
  (sigla: "REM", nome: [Lavoro remoto]),
  (sigla: "HOOK", nome: [Hook e punti di estensione]),
  (sigla: "DOC", nome: [Documentazione, commenti, codice morto, build e test]),
)

#let area-di(p) = p.id.split("-").at(0)

// ---------------------------------------------------------------------------
// I problemi
// ---------------------------------------------------------------------------

#let problemi = (
  // ------------------------------------------------------------------ BUF
  (
    id: "BUF-1",
    gravita: "media",
    verificato: true,
    stato: "risolto",
    commit: "000b0a8",
    titolo: [`undo` e `redo` modificano il testo senza passare dalle due porte delle modifiche],
  ),
  (
    id: "BUF-2",
    gravita: "media",
    verificato: true,
    stato: "risolto",
    commit: "64e33a3",
    titolo: [`cursor_pos()` costa O(posizione): ogni fotogramma rilegge il buffer fino al punto],
  ),
  (
    id: "BUF-3",
    gravita: "bassa",
    verificato: false,
    stato: "risolto",
    commit: "2ae6b6d",
    titolo: [`GapBuffer::clone` è `todo!()` e `find_forward` va in underflow su un buffer vuoto],
  ),
  (
    id: "BUF-4",
    gravita: "bassa",
    verificato: true,
    stato: "risolto",
    commit: "38f2223",
    titolo: [In un buffer in sola lettura molti comandi non dicono nulla, e `kill-rectangle` conserva un blocco che non ha tolto],
  ),
  (
    id: "BUF-5",
    gravita: "bassa",
    verificato: true,
    stato: "risolto",
    commit: "COMMIT-BUF-5",
    titolo: [Elencare i buffer di un progetto chiede la radice di ogni buffer a ogni elenco],
  ),
  // ------------------------------------------------------------------ CMD
  (
    id: "CMD-1",
    gravita: "media",
    verificato: true,
    stato: "risolto",
    commit: "b9873db",
    titolo: [I caratteri non ASCII non si possono digitare],
    breve: [Tasti non ASCII: non digitabili con la configurazione predefinita],
    dove: [`input.rs` (`fill_default_keymaps`, che lega a `self-insert` solo l'ASCII stampabile, e `Keymap::binding`, con il ripiego per i caratteri), `editor/keys.rs` (`EditorState::handle_key_event`)],
    verifica: [Riprodotto sulla revisione `3d846f1`: premendo `è` l'area messaggi mostra «è is undefined»; `(define-key nil "è" 'forward-char)` ora restituisce `t`.],
    cosa: [La mappa globale lega a `self-insert` un tasto per ogni carattere da spazio a tilde; ogni altro carattere arriva alla risoluzione dei tasti senza un comando. Da `0a87fee` `parse_key` conta i caratteri e non i byte, quindi un carattere non ASCII si può legare, e una mappa può dare un comando a tutti i caratteri senza un legame, con `(define-key MAPPA "<char>" COMANDO)`. Ma lo fanno solo le mappe di vim: la mappa globale non ne ha uno.],
    effetto: [Con la configurazione predefinita l'editor è inutilizzabile per scrivere in italiano, francese, tedesco o in qualunque lingua con lettere accentate, e per i simboli tipografici (`€`, `°`, `«»`).],
    correzione: [Dare alla mappa globale un comando per i caratteri, che inserisca il carattere premuto, come fa `self-insert-command` di Emacs.],
  ),
  (
    id: "CMD-2",
    gravita: "media",
    verificato: false,
    stato: "risolto",
    commit: "3fb5e18",
    titolo: [Mancano Canc, Inizio, Fine, PagSu, PagGiù e i tasti funzione],
  ),
  (
    id: "CMD-3",
    gravita: "media",
    verificato: true,
    stato: "risolto",
    commit: "d86f0ea",
    titolo: [Argomenti numerici enormi: allocazioni che terminano il processo e panic],
  ),
  (
    id: "CMD-4",
    gravita: "bassa",
    verificato: true,
    stato: "risolto",
    commit: "02f67d9",
    titolo: [Le combinazioni di modificatori in `define-key` sono limitate e un errore va solo nel registro],
  ),
  (
    id: "CMD-5",
    gravita: "bassa",
    verificato: true,
    stato: "risolto",
    commit: "02f67d9",
    titolo: [`self-insert` ignora l'argomento prefisso],
  ),
  (
    id: "CMD-6",
    gravita: "bassa",
    verificato: false,
    stato: "risolto",
    commit: "02f67d9",
    titolo: [Un conteggio negativo non inverte i comandi che cancellano],
  ),
  (
    id: "CMD-7",
    gravita: "bassa",
    verificato: false,
    stato: "risolto",
    commit: "38c8fb0",
    titolo: [Su Windows un incolla tiene i ritorni a capo CR, e lì quattro test dell'incolla fallirebbero],
  ),
  (
    id: "CMD-8",
    gravita: "bassa",
    verificato: true,
    stato: "risolto",
    commit: "02f67d9",
    titolo: [`close-floating-window` senza finestre flottanti sposta il focus sulla finestra 0, anche quando non esiste],
  ),
  (
    id: "CMD-9",
    gravita: "bassa",
    verificato: true,
    stato: "risolto",
    commit: "38c8fb0",
    titolo: [In vim ogni sessione di Insert copia e confronta il buffer intero],
  ),
  (
    id: "CMD-10",
    gravita: "bassa",
    verificato: true,
    stato: "risolto",
    commit: "38c8fb0",
    titolo: [In vim `.` ripete più avanti un inserimento scritto davanti allo stesso carattere, e dopo `cw` ed Esc porta il cursore alla fine del buffer],
  ),
  (
    id: "CMD-11",
    gravita: "bassa",
    verificato: false,
    stato: "risolto",
    commit: "COMMIT-CMD-11",
    titolo: [Le tab non si salvano nella sessione],
  ),
  (
    id: "CMD-12",
    gravita: "bassa",
    verificato: false,
    stato: "risolto",
    commit: "COMMIT-CMD-12",
    titolo: [Mancano `previous-buffer` e `next-buffer`, che percorrerebbero la storia di una finestra],
  ),
  (
    id: "CMD-13",
    gravita: "bassa",
    verificato: true,
    stato: "risolto",
    commit: "COMMIT-CMD-13",
    titolo: [In una tab di progetto `C-x b` non offre i buffer di nessun progetto che la tab mostra],
  ),
  // ------------------------------------------------------------------ MIN
  (
    id: "MIN-1",
    gravita: "alta",
    verificato: true,
    stato: "risolto",
    commit: "b8829ad567399b388a0bc9dedf517a9718ac9b6b",
    titolo: [Due domande aperte insieme condividono `*Minibuffer*` e lasciano una finestra fantasma],
    breve: [Prompt annidati: testo perso e finestra flottante fantasma],
    dove: [`primitives/minibuffer.rs` (`default-minibuffer-prompt`, che usa sempre il nome `*Minibuffer*`), `editor/windows.rs` (`EditorState::open_floating_window`), `editor/buffers.rs` (`EditorState::close_buffer`, che chiude la *prima* finestra flottante che mostra il buffer)],
    verifica: [Riprodotto sulla revisione `3d846f1` con la sequenza `M-x one`, `M-x two`, Escape: con i due prompt aperti ci sono due finestre flottanti su `*Minibuffer*` e `one` è sparito; dopo Escape il fuoco è su `*scratch*` e una finestra flottante su `*Minibuffer*` resta aperta.],
    cosa: [Ogni prompt crea il buffer `*Minibuffer*` e una finestra flottante che lo mostra. Un secondo prompt aperto mentre il primo è ancora aperto (un `M-x` dentro `M-x`, o un comando che fa una domanda mentre un prompt è aperto) riusa lo stesso buffer, quindi il testo del primo si perde e le due finestre mostrano lo stesso testo. Escape chiude il buffer e la *prima* finestra trovata, cioè quella del prompt esterno. Resta così a schermo la finestra del prompt interno, senza un buffer valido, e il fuoco torna a `*scratch*`. Il prompt successivo riusa il nome, e la finestra fantasma ne mostra il testo.],
    effetto: [Una finestra che non si può più chiudere copre parte dello schermo fino al riavvio, e la risposta che l'utente stava scrivendo nel prompt esterno è persa.],
    correzione: [Nomi di buffer distinti per prompt (`*Minibuffer-1*`…) e una pila di prompt, oppure rifiutare un secondo prompt finché il primo è aperto, come fa Emacs senza `enable-recursive-minibuffers`. In `close_buffer`, chiudere *tutte* le finestre flottanti che mostrano il buffer.],
  ),
  (
    id: "MIN-2",
    gravita: "media",
    verificato: true,
    stato: "risolto",
    commit: "041145b",
    titolo: [`C-g` dentro il minibuffer non annulla la domanda],
  ),
  (
    id: "MIN-3",
    gravita: "bassa",
    verificato: true,
    stato: "risolto",
    commit: "5a89afd",
    titolo: [Il contenuto del minibuffer viene sostituito senza passare dalle porte delle modifiche, e solo fino al punto],
  ),
  (
    id: "MIN-4",
    gravita: "bassa",
    verificato: true,
    stato: "risolto",
    commit: "b14b96d",
    titolo: [Un `minibuffer-read` con MODE nil apre il prompt nel modo `nil`, dove Invio ed Esc non rispondono],
  ),
  (
    id: "MIN-5",
    gravita: "media",
    verificato: true,
    stato: "risolto",
    commit: "5a89afd",
    titolo: [`minibuffer-choose-completion` scrive nel buffer corrente, anche quando non è il prompt],
  ),
  // ------------------------------------------------------------------ FIL
  (
    id: "FIL-1",
    gravita: "alta",
    verificato: true,
    stato: "risolto",
    commit: "7d922071baf5fa4d98fbf1c02654c1f137fc8796",
    titolo: [Un salvataggio fallito con `C-x C-s` non viene segnalato],
    breve: [`save-buffer` fallito: solo una riga nel registro],
    dove: [`primitives/files.rs` (`save-buffer`, `save-buffer--overwrite`, e `write_buffer`, con cui salvano anche `save-some-buffers` e l'uscita, in `primitives/quit.rs`); per confronto `write-file`],
    verifica: [Riprodotto sulla revisione `3d846f1`: `save-buffer` in un buffer senza file lascia l'area messaggi invariata e scrive «No file associated with this buffer» solo nel registro. Il caso dell'analisi, un percorso in una directory inesistente, passa dallo stesso ramo, che non è cambiato.],
    cosa: [L'errore di `std::fs::write` viene passato a `log_diagnostic`, che scrive nel registro e non nell'area messaggi. `write-file`, al contrario, lo mostra. La docstring di `save-buffer` ora dice che il motivo di un fallimento va nel registro.],
    effetto: [Chi salva su un disco pieno, su un file senza permessi di scrittura o su un percorso che non esiste più crede di aver salvato. L'unico avviso arriva all'uscita, con la domanda «… is unsaved. Quit anyway?», e solo se il buffer è ancora segnato come modificato.],
    correzione: [Mostrare nell'area messaggi sia «Wrote PERCORSO» sia «Cannot save PERCORSO: motivo», come fa `write-file`.],
  ),
  (
    id: "FIL-2",
    gravita: "media",
    verificato: false,
    stato: "risolto",
    commit: "fdf930d",
    titolo: [I file vengono scritti sul posto: un errore a metà li lascia troncati],
  ),
  (
    id: "FIL-3",
    gravita: "media",
    verificato: true,
    stato: "risolto",
    commit: "de075c1",
    titolo: [Un file non UTF-8 non si apre e non viene detto nulla],
  ),
  (
    id: "FIL-4",
    gravita: "bassa",
    verificato: false,
    stato: "risolto",
    commit: "848d312",
    titolo: [Una modifica fatta durante il salvataggio può restare non salvata ma non segnata],
  ),
  (
    id: "FIL-5",
    gravita: "bassa",
    verificato: false,
    stato: "risolto",
    commit: "848d312",
    titolo: [Il salvataggio automatico segna come salvato anche un tentativo fallito],
  ),
  (
    id: "FIL-6",
    gravita: "bassa",
    verificato: true,
    stato: "risolto",
    commit: "848d312",
    titolo: [Con `auto-save-directory`, due percorsi diversi possono avere la stessa copia],
  ),
  // ------------------------------------------------------------------ AVV
  (
    id: "AVV-1",
    gravita: "alta",
    stato: "risolto",
    commit: "58d0b0d",
    titolo: [L'editor non parte se la directory corrente non è scrivibile],
  ),
  (
    id: "AVV-2",
    gravita: "media",
    verificato: true,
    stato: "risolto",
    commit: "7433e5d",
    titolo: [Gli errori di sintassi nei file Lisp caricati vengono ignorati in silenzio],
  ),
  (
    id: "AVV-3",
    gravita: "media",
    stato: "risolto",
    commit: "a20f050",
    titolo: [Un errore di scrittura del registro manda l'editor in panic],
  ),
  (
    id: "AVV-4",
    gravita: "bassa",
    stato: "risolto",
    commit: "a20f050",
    titolo: [Il registro in memoria cresce senza limite],
  ),
  (
    id: "AVV-5",
    gravita: "bassa",
    verificato: false,
    stato: "risolto",
    commit: "d86f0ea",
    titolo: [La configurazione predefinita viene scritta solo se manca],
  ),
  (
    id: "AVV-6",
    gravita: "bassa",
    verificato: true,
    stato: "risolto",
    commit: "4ec00df",
    titolo: [Due editor aperti insieme scrivono lo stesso `rsedit.log` e si cancellano le righe a vicenda],
  ),
  (
    id: "AVV-7",
    gravita: "media",
    verificato: true,
    stato: "risolto",
    commit: "7433e5d",
    titolo: [Un errore in `init.lisp`, o in un modulo che richiede, impedisce all'editor di partire],
  ),
  (
    id: "AVV-8",
    gravita: "bassa",
    verificato: false,
    stato: "risolto",
    commit: "4ec00df",
    titolo: [Senza la directory della cache l'editor gira senza file di registro, e non lo dice],
  ),
  (
    id: "AVV-9",
    gravita: "media",
    verificato: true,
    stato: "risolto",
    commit: "6f6a2b3",
    titolo: [Un percorso della configurazione che non è UTF-8, o un eseguibile senza percorso, mandano l'editor in panic all'avvio],
  ),
  // ------------------------------------------------------------------ BKG
  (
    id: "BKG-1",
    gravita: "alta",
    stato: "risolto",
    commit: "6de16a1",
    titolo: [Un panic in un lavoro di background uccide per sempre il thread condiviso],
  ),
  (
    id: "BKG-2",
    gravita: "bassa",
    verificato: false,
    stato: "risolto",
    commit: "c65efad",
    titolo: [Un lavoro dell'editor che va in panic sparisce per tutta la sessione, e lo dice solo il registro],
  ),
  (
    id: "BKG-3",
    gravita: "bassa",
    verificato: false,
    stato: "risolto",
    commit: "c65efad",
    titolo: [`setenv` cambia l'ambiente del processo mentre il codice C di un altro thread può leggerlo],
  ),
  // ------------------------------------------------------------------ SIN
  (
    id: "SIN-1",
    gravita: "media",
    verificato: true,
    stato: "risolto",
    commit: "173d8f5",
    titolo: [Una regione di sintassi che corrisponde alla stringa vuota blocca il thread di background],
  ),
  (
    id: "SIN-2",
    gravita: "media",
    verificato: true,
    stato: "risolto",
    commit: "173d8f5",
    titolo: [Colorare una riga molto lunga costa un tempo quadratico nella sua lunghezza],
  ),
  (
    id: "SIN-3",
    gravita: "bassa",
    stato: "risolto",
    commit: "cf0d8ac",
    titolo: [`write-file` che cambia il modo lascia i colori del modo precedente],
  ),
  (
    id: "SIN-4",
    gravita: "bassa",
    verificato: false,
    stato: "risolto",
    commit: "5aead86",
    titolo: [`make-mode` su un modo esistente lo sostituisce con uno vuoto],
  ),
  (
    id: "SIN-5",
    gravita: "bassa",
    verificato: false,
    stato: "risolto",
    commit: "5aead86",
    titolo: [Il registro delle facce cresce per sempre e l'indice è a 16 bit],
  ),
  (
    id: "SIN-6",
    gravita: "media",
    verificato: true,
    stato: "risolto",
    commit: "faa4694",
    titolo: [`forward-sexp` dall'interno di un simbolo salta alla fine dell'espressione successiva],
  ),
  (
    id: "SIN-7",
    gravita: "bassa",
    verificato: true,
    stato: "risolto",
    commit: "173d8f5",
    titolo: [Una regola con GROUP colora tutta la corrispondenza quando il gruppo non vi prende parte],
  ),
  (
    id: "SIN-8",
    gravita: "media",
    verificato: true,
    stato: "risolto",
    commit: "faa4694",
    titolo: [`forward-sexp`, `kill-sexp` e `down-list` alla fine di una lista proseguono nelle liste che seguono],
  ),
  (
    id: "SIN-9",
    gravita: "bassa",
    verificato: true,
    stato: "risolto",
    commit: "faa4694",
    titolo: [`forward-sexp` si ferma alla fine di un commento a blocchi ma scavalca un commento di riga],
  ),
  // ------------------------------------------------------------------ RIC
  (
    id: "RIC-1",
    gravita: "media",
    verificato: true,
    stato: "risolto",
    commit: "3f1df42",
    titolo: [Una sostituzione con un'espressione che può essere vuota mette tutte le sostituzioni nello stesso punto],
  ),
  (
    id: "RIC-2",
    gravita: "media",
    verificato: true,
    stato: "risolto",
    commit: "3f1df42",
    titolo: [La ricerca all'indietro con un'espressione regolare costa un tempo quadratico],
  ),
  (
    id: "RIC-3",
    gravita: "bassa",
    verificato: true,
    stato: "risolto",
    commit: "3f1df42",
    titolo: [Ogni sostituzione è un gruppo di annullamento a sé],
  ),
  (
    id: "RIC-4",
    gravita: "bassa",
    verificato: true,
    stato: "risolto",
    commit: "3f1df42",
    titolo: [Limiti della ricerca confinata a una regione e delle scansioni su righe lunghe],
  ),
  (
    id: "RIC-5",
    gravita: "bassa",
    verificato: true,
    stato: "risolto",
    commit: "01f27b2",
    titolo: [I risultati di occur, grep e compile puntano a righe che si spostano],
  ),
  (
    id: "RIC-6",
    gravita: "bassa",
    stato: "risolto",
    commit: "1aa5cf7",
    titolo: [Alla fine di una ricerca incrementale il mark non è dove la ricerca è cominciata],
  ),
  (
    id: "RIC-7",
    gravita: "bassa",
    verificato: true,
    stato: "risolto",
    commit: "01f27b2",
    titolo: [Una lista di `M-s o` e una di `M-s g` aprono due strisce, una sopra l'altra],
  ),
  (
    id: "RIC-8",
    gravita: "bassa",
    verificato: true,
    stato: "risolto",
    commit: "01f27b2",
    titolo: [Un `query-replace` lasciato con un altro tasto resta aperto, con la corrispondenza evidenziata],
  ),
  (
    id: "RIC-9",
    gravita: "bassa",
    verificato: true,
    stato: "risolto",
    commit: "b14b96d",
    titolo: [`results-put` e `results-select` prendono un BUFFER nil come il buffer chiamato `nil`],
  ),
  (
    id: "RIC-10",
    gravita: "bassa",
    verificato: true,
    stato: "risolto",
    commit: "287a2eb",
    titolo: [Il segno di un risultato in un file resta quando la visita passa a un altro file],
  ),
  (
    id: "RIC-11",
    gravita: "media",
    verificato: false,
    stato: "risolto",
    commit: "COMMIT-RIC-11",
    titolo: [Due compilazioni insieme: `compile` segue solo l'ultima],
  ),
  // ------------------------------------------------------------------ SHL
  (
    id: "SHL-1",
    gravita: "media",
    stato: "risolto",
    commit: "02ea0e7",
    titolo: [Un comando che scrive molto su stderr si blocca],
  ),
  (
    id: "SHL-2",
    gravita: "media",
    stato: "risolto",
    commit: "02ea0e7",
    titolo: [Un solo byte non UTF-8 nell'output interrompe il comando],
  ),
  (
    id: "SHL-3",
    gravita: "bassa",
    stato: "risolto",
    commit: "02ea0e7",
    titolo: [Non c'è modo di fermare un comando in corso],
  ),
  (
    id: "SHL-4",
    gravita: "bassa",
    verificato: true,
    stato: "risolto",
    commit: "a8e71ca",
    titolo: [Il nome di una pagina di manuale viene passato alla shell senza virgolette],
  ),
  (
    id: "SHL-5",
    gravita: "bassa",
    verificato: true,
    stato: "risolto",
    commit: "a8e71ca",
    titolo: [Un comando di shell che ignora `TERM` sopravvive all'editor],
  ),
  (
    id: "SHL-6",
    gravita: "bassa",
    verificato: false,
    stato: "risolto",
    commit: "COMMIT-SHL-6",
    titolo: [In una tab di progetto `M-!` scrive nell'unico `*Shell Output*`],
  ),
  // ------------------------------------------------------------------ TUI
  (
    id: "TUI-1",
    gravita: "alta",
    verificato: true,
    stato: "risolto",
    commit: "543ef5f737128145564112ee107c058f11835942",
    titolo: [I caratteri di controllo del testo arrivano al terminale: un file può comandarlo],
    breve: [Caratteri di controllo stampati così come sono: iniezione di sequenze nel terminale],
    dove: [`ui/layout.rs` (`Row::plain`, `compose_row`, `Layout::visible_text`: copiano i caratteri senza filtrarli), `src/tui/render.rs` (`draw_clipped_row`, che li stampa con `Print`)],
    verifica: [Riprodotto nell'analisi di `08a853d`: in un file che contiene `ESC ] 52 ; c ; aGk= ESC \` la riga della fotografia conteneva la sequenza intatta, che la TUI scrive sul terminale. `ui/layout.rs` non è cambiato da allora, e il disegno della TUI, oggi in `src/tui/render.rs`, solo di posto.],
    cosa: [Tra il buffer e il terminale nessuno sostituisce i caratteri di controllo (ESC, BEL, CR, BS, DEL, i controlli C1). Il terminale li esegue. Passa dalla stessa strada l'uscita dei comandi, che da `02ea0e7` arriva decodificata dai byte così com'è. La GUI (`src/gui/paint.rs`) salta invece i caratteri di controllo.],
    effetto: [Aprire un file, guardare l'output di un comando, un risultato di grep o una pagina di manuale che contengono sequenze di escape fa eseguire quelle sequenze al terminale. OSC 52 riscrive gli appunti di sistema: l'utente incollerà poi in una shell un comando scelto da chi ha preparato il file. OSC 0 cambia il titolo della finestra; le sequenze CSI spostano il cursore, cancellano lo schermo o cambiano i colori. Anche senza malizia, un `\r` o un `\b` in un file rovinano la visualizzazione.],
    correzione: [Al momento del disegno, sostituire i controlli (U+0000–U+001F tranne il tab, U+007F, U+0080–U+009F) con una rappresentazione visibile, come `^[` in Emacs o il carattere `␛`, contandone la larghezza nella mappa delle colonne.],
  ),
  (
    id: "TUI-2",
    gravita: "alta",
    verificato: false,
    stato: "risolto",
    commit: "67a6a1d7a4e09d2854c57137dcaa564cd3360de0",
    titolo: [Un panic o un errore di I/O lasciano il terminale in raw mode],
    breve: [Nessun ripristino del terminale su panic o errore],
    dove: [`src/tui/mod.rs` (`tui_main`), `src/main.rs` (`main`: nessun `panic::set_hook`, nessun `catch_unwind`; la guardia `ShutDownOnExit` ferma solo il lavoro in background)],
    verifica: [Dalla lettura del codice: nessun `set_hook`, e `catch_unwind` solo nel WorkManager. Un panic che lo innesca oggi è quello di #link(<TUI-5>)[TUI-5], riprodotto sulla revisione `3d846f1`.],
    cosa: [`tui_main` attiva il raw mode, il bracketed paste e, a richiesta, la cattura del mouse, e li disattiva solo sul percorso di uscita normale. Un panic nel thread dei comandi risale fuori da `main` senza ripristinarli; ogni `?` su un errore di I/O nel ciclo (`terminal::size`, `render_frame`, la cattura del mouse, un errore del thread che legge il terminale) esce da `tui_main` saltando il ripristino. Anche un panic che il WorkManager intercetta, in un lavoro di background, scrive il suo messaggio su stderr, sopra lo schermo.],
    effetto: [Dopo un crash la shell non mostra ciò che si digita, Invio non funziona e i clic del mouse stampano sequenze di escape. L'utente deve digitare `reset` alla cieca. Il messaggio del panic stesso viene stampato «a scalini», in raw mode.],
    correzione: [Una struttura di guardia il cui `Drop` ripristina il terminale, più un `panic::set_hook` che ripristina prima di stampare il messaggio.],
  ),
  (
    id: "TUI-3",
    gravita: "media",
    verificato: true,
    stato: "risolto",
    commit: "efc7540",
    titolo: [Le tabulazioni non vengono espanse],
  ),
  (
    id: "TUI-4",
    gravita: "media",
    verificato: false,
    stato: "risolto",
    commit: "efc7540",
    titolo: [I caratteri larghi contano come una colonna],
  ),
  (
    id: "TUI-5",
    gravita: "media",
    verificato: true,
    stato: "risolto",
    commit: "efc7540",
    titolo: [Un colore esadecimale con caratteri non ASCII manda l'editor in panic],
  ),
  (
    id: "TUI-6",
    gravita: "bassa",
    verificato: false,
    stato: "risolto",
    commit: "b5046e0",
    titolo: [Le finestre flottanti non mostrano colori di sintassi né overlay],
  ),
  (
    id: "TUI-7",
    gravita: "bassa",
    verificato: false,
    stato: "risolto",
    commit: "b5046e0",
    titolo: [`%p` nella riga di stato dice `All` solo per un buffer di una riga],
  ),
  (
    id: "TUI-8",
    gravita: "bassa",
    verificato: false,
    stato: "risolto",
    commit: "b5046e0",
    titolo: [La TUI non usa lo schermo alternativo],
  ),
  // ------------------------------------------------------------------ GUI
  (
    id: "GUI-1",
    gravita: "bassa",
    verificato: false,
    stato: "risolto",
    commit: "b5046e0",
    titolo: [La finestra grafica si aggiorna ogni 250 ms anche quando nulla cambia],
  ),
  // ------------------------------------------------------------------ REM
  (
    id: "REM-1",
    gravita: "bassa",
    verificato: false,
    stato: "risolto",
    commit: "COMMIT-REM-1",
    titolo: [Gli agenti delle versioni vecchie restano sulla macchina remota],
  ),
  (
    id: "REM-2",
    gravita: "bassa",
    verificato: false,
    stato: "risolto",
    commit: "COMMIT-REM-2",
    titolo: [Su una macchina con la home `noexec` l'agente non parte, e non c'è un altro posto in cui metterlo],
  ),
  (
    id: "REM-3",
    gravita: "bassa",
    verificato: false,
    stato: "aperto",
    titolo: [Due client sulla stessa sessione vedono la stessa tab scelta],
    breve: [Due client remoti: una tab scelta per tutti e due],
    dove: [`managers/tabs.rs` (`Tabs::selected`), `managers/windows.rs` (un solo albero in vista)],
    verifica: [Dalla lettura del codice: la tab scelta e l'albero in vista sono uno per l'editor, e la fotografia che va ai client è una.],
    cosa: [Con il taglio allo schermo due client possono guardare la stessa sessione. La tab scelta è dell'editor, non del client: quando uno la cambia, cambia anche lo schermo dell'altro.],
    effetto: [Due persone, o due finestre, sulla stessa sessione non possono lavorare in due tab diverse.],
    correzione: [Una tab scelta per client chiederebbe due alberi in vista, cioè due frame: da vedere se serve.],
  ),
  // ------------------------------------------------------------------ HOOK
  (
    id: "HOOK-1",
    gravita: "bassa",
    verificato: false,
    stato: "risolto",
    commit: "COMMIT-HOOK-1",
    titolo: [La pagina dei modi dice che `post-command-hook` salta i comandi falliti, e che ricaricare un modo ne toglie gli hook],
  ),
  (
    id: "HOOK-2",
    gravita: "media",
    verificato: false,
    stato: "risolto",
    commit: "COMMIT-HOOK-2",
    titolo: [Gli hook non sono dichiarati: un nome sbagliato non dice nulla, e non si vede che cosa c'è su un hook],
  ),
  (
    id: "HOOK-3",
    gravita: "media",
    verificato: false,
    stato: "risolto",
    commit: "COMMIT-HOOK-3",
    titolo: [Un modulo non può eseguire hook propri, e nessun hook passa argomenti],
  ),
  (
    id: "HOOK-4",
    gravita: "bassa",
    verificato: false,
    stato: "risolto",
    commit: "COMMIT-HOOK-4",
    titolo: [`after-resize-hook` è una variabile di lambda con argomenti, diversa da ogni altro hook],
  ),
  (
    id: "HOOK-5",
    gravita: "media",
    verificato: false,
    stato: "risolto",
    commit: "COMMIT-HOOK-5",
    titolo: [Una funzione che fallisce in `pre-command-hook` o `post-command-hook` fallisce a ogni tasto],
  ),
  (
    id: "HOOK-6",
    gravita: "media",
    verificato: false,
    stato: "aperto",
    titolo: [Gli agganci dei moduli sono variabili a funzione singola, concatenate a mano],
    breve: [`compile-run-function` e simili: una funzione sola, e la precedente salvata a mano],
    dove: [`core/lisp/features/project.lisp` (`project--compile-before`, `project--eshell-before`, `project--shell-before`, `project--listed-before`), e le variabili `listed-buffers-function`, `eshell-open-function`, `compile-run-function`, `shell-command-run-function`, `lsp-root-function`],
    verifica: [Dalla lettura del codice: `project` salva la funzione che c'era prima e la chiama quando non risponde.],
    cosa: [Ogni aggancio tiene una funzione. Un secondo modulo che vuole la stessa cosa deve salvare la precedente e chiamarla, e l'ordine in cui i moduli si caricano decide chi risponde. I nomi seguono due regole: con gli asterischi nel nucleo (`*minibuffer-read-function*`), senza nei moduli.],
    effetto: [Due moduli sullo stesso aggancio si pestano i piedi se uno dei due non concatena, o se si caricano in un altro ordine.],
    correzione: [Hook `-functions` eseguiti fino alla prima risposta: `listed-buffers-functions`, `eshell-open-functions`, `compile-run-functions`, `shell-command-run-functions`, `lsp-root-functions`; le variabili vecchie vanno via. Gli agganci del nucleo con gli asterischi, che sostituiscono l'interfaccia, restano a funzione singola, e la pagina dei modi dice la regola.],
  ),
  (
    id: "HOOK-7",
    gravita: "media",
    verificato: false,
    stato: "aperto",
    titolo: [Nessun hook alla fine dell'avvio],
    breve: [Avvio: un modulo non sa quando la sessione è letta e i file aperti],
    dove: [`src/main.rs` (dopo `load_session` e la catena di `find-file-async`)],
    verifica: [Dalla lettura del codice e della pagina `session`: un modulo che `init.lisp` carica trova i valori della sessione solo dal primo comando.],
    cosa: [`init.lisp` gira prima che la sessione sia letta e prima che i file della riga di comando siano aperti, e dopo non gira nulla di Lisp. Emacs ha `after-init-hook` e `emacs-startup-hook`.],
    effetto: [Un modulo che vuole rifare qualcosa all'avvio dai valori della sessione aspetta il primo comando; il ripristino delle tab ha dovuto farlo il nucleo.],
    correzione: [`after-init-hook`, dopo `init.lisp` e la lettura della sessione; `editor-startup-hook`, aperti i file della riga di comando.],
  ),
  (
    id: "HOOK-8",
    gravita: "media",
    verificato: false,
    stato: "aperto",
    titolo: [Nessun hook quando una finestra cambia buffer, quando cambia la finestra scelta o la disposizione],
    breve: [Finestre: nessun hook sui cambi],
    dove: [`managers/windows.rs`, `editor/background.rs` (`tick`), `editor/commands.rs`],
    verifica: [Dalla lettura del codice: l'unico hook delle finestre è `window-size-change-functions` (prima `after-resize-hook`, HOOK-4), della cornice.],
    cosa: [Chi vuole sapere che una finestra mostra un altro buffer, o che il focus è passato a un'altra finestra, legge lo stato in `post-command-hook` e lo confronta con quello di prima, come fa la passeggiata di `previous-buffer`. Emacs ha `window-buffer-change-functions`, `window-selection-change-functions` e `window-configuration-change-hook`, eseguiti una volta prima del ridisegno.],
    effetto: [Ogni modulo che segue le finestre rifà lo stesso confronto, e non vede ciò che cambia fra un comando e l'altro.],
    correzione: [I tre hook, eseguiti una volta per comando e in `tick` dal confronto di una fotografia delle finestre.],
  ),
  (
    id: "HOOK-9",
    gravita: "media",
    verificato: false,
    stato: "aperto",
    titolo: [La fine di un comando di shell non chiama nulla, e `compile` guarda l'ultima riga ogni 250 ms],
    breve: [Comandi di shell: nessun hook alla fine],
    dove: [`primitives/shell.rs` (dove si scrive `--- exited N ---`), `core/lisp/features/compile.lisp` (`compilation--ended-p`)],
    verifica: [Dalla lettura del codice.],
    cosa: [`shell-command-start` scrive come è finito il comando come ultima riga dell'uscita e non avvisa nessuno. `compile` lo scopre rileggendo l'ultima riga a ogni passo del suo lavoro; un modulo che vuole fare qualcosa alla fine di una build non ha dove agganciarsi. Emacs ha la sentinella dei processi e `compilation-finish-functions`.],
    effetto: [Nessuna notifica a fine build, nessun salto automatico al primo errore, e la fine si vede con un ritardo fino a un quarto di secondo.],
    correzione: [`shell-command-end-functions`, con il buffer e il modo in cui è finito, eseguito sul thread dei comandi; `compilation-finish-functions` in `compile`, che non rilegge più l'ultima riga per sapere se è finito.],
  ),
  (
    id: "HOOK-10",
    gravita: "media",
    verificato: false,
    stato: "aperto",
    titolo: [L'uscita non chiede dei processi ancora vivi, e un modulo non può fermarla],
    breve: [Uscita: nessuna domanda per i processi, nessun veto],
    dove: [`primitives/quit.rs` (`quit`, `quit--confirm`), `editor/work.rs`],
    verifica: [Dalla lettura del codice: `quit` chiede solo dei buffer non salvati.],
    cosa: [Una shell con un programma che gira, o una build a metà, si fermano all'uscita senza domande. Emacs chiede dei processi vivi (`confirm-kill-processes`), un processo può chiedere di non essere nominato, e `kill-emacs-query-functions` lascia a un modulo l'ultima parola.],
    effetto: [Si perde un lavoro in corso per un `C-x C-c` di troppo.],
    correzione: [`kill-editor-query-functions`, eseguito fino al primo nil prima di uscire; `confirm-kill-processes`, con un'opzione `:query` in `process-start` e `shell-command-start` per i processi interni, come quelli di LSP.],
  ),
  (
    id: "HOOK-11",
    gravita: "bassa",
    verificato: false,
    stato: "aperto",
    titolo: [Le modifiche fatte fuori da un comando si vedono solo al tasto dopo],
    breve: [Modifiche fuori dai comandi: nessun avviso],
    dove: [`primitives/edits.rs` (`track-changes-begin`), `core/lisp/features/lsp.lisp`, `preview.lisp`, `completion.lisp`],
    verifica: [Dalla lettura del codice: i moduli guardano `buffer-modified-tick` in `post-command-hook`.],
    cosa: [`track-changes-begin` dice che cosa è cambiato a chi lo chiede, ma non avvisa che qualcosa è cambiato. I moduli lo chiedono dopo ogni comando: una rilettura del file, l'uscita di un processo o un lavoro in background cambiano il buffer senza un comando, e nessuno se ne accorge fino al tasto dopo.],
    effetto: [Dopo una rilettura automatica il server LSP, l'anteprima e il completamento restano indietro finché non si preme un tasto.],
    correzione: [Un SIGNAL facoltativo in `track-changes-begin`, chiamato una volta, fra un comando e l'altro, quando il buffer seguito cambia, come in `track-changes` di Emacs 30; il modello resta quello a richiesta.],
  ),
  (
    id: "HOOK-12",
    gravita: "bassa",
    verificato: false,
    stato: "aperto",
    titolo: [Nessun hook prima della chiusura di un buffer, né per impedirla],
    breve: [Chiusura di un buffer: solo `after-close-hook`],
    dove: [`editor/buffers.rs` (`close_buffer`)],
    verifica: [Dalla lettura del codice.],
    cosa: [`after-close-hook` gira quando il buffer non c'è più. Chi vuole salvare qualcosa del buffer, o chiedere prima di chiudere una shell con un processo vivo, non ha un momento in cui il buffer è ancora lì. Emacs ha `kill-buffer-hook`, con il buffer ancora corrente, e `kill-buffer-query-functions`.],
    effetto: [`C-x k` su una shell occupata la chiude senza chiedere.],
    correzione: [`before-close-hook`, con il buffer corrente, e `close-buffer-query-functions`, eseguito fino al primo nil.],
  ),
  (
    id: "HOOK-13",
    gravita: "bassa",
    verificato: false,
    stato: "aperto",
    titolo: [Nessun hook all'apertura e alla chiusura del minibuffer],
    breve: [Minibuffer: nessun hook],
    dove: [`feature/minibuffer.rs`],
    verifica: [Dalla lettura del codice.],
    cosa: [Un prompt si apre e si chiude senza hook: chi vuole cambiare qualcosa mentre si risponde --- Vim, un metodo di input, un'interfaccia di completamento --- lo scopre in `post-command-hook`. Emacs ha `minibuffer-setup-hook` e `minibuffer-exit-hook`.],
    effetto: [Ogni modulo che si adatta al prompt lo indovina dal buffer corrente.],
    correzione: [`minibuffer-setup-hook` e `minibuffer-exit-hook`, con il buffer del prompt corrente.],
  ),
  (
    id: "HOOK-14",
    gravita: "bassa",
    verificato: false,
    stato: "aperto",
    titolo: [Nessun hook quando cambia la directory di un buffer, prima di scrivere la sessione, o quando cambia il focus],
    breve: [Directory, sessione e focus: nessun hook],
    dove: [`primitives/file_names.rs` (`set-buffer-directory`), `editor/session.rs` (`session_to_save`), `src/tui`, `src/gui`],
    verifica: [Dalla lettura del codice.],
    cosa: [Il progetto di un buffer dipende dalla sua directory, che `cd` cambia senza dirlo: BUF-5 ha dovuto tenerla nella chiave. Un modulo che tiene uno stato nella sessione lo scrive a ogni cambio, perché non sa quando la sessione si scrive. Il terminale e la finestra non dicono all'editor quando perdono il focus.],
    effetto: [Stato tenuto a mano e scritto troppo spesso; nessun salvataggio o controllo al cambio di focus.],
    correzione: [`after-set-buffer-directory-hook`, `before-session-save-hook` e `after-focus-change-functions`, quest'ultimo dagli eventi del terminale, della finestra grafica e dei client.],
  ),
  (
    id: "HOOK-15",
    gravita: "bassa",
    verificato: false,
    stato: "aperto",
    titolo: [Mancano gli hook minori: ricerca, mark, tema, segnalazioni, connessioni remote, tab rinominate, primo cambiamento],
    breve: [Hook minori mancanti],
    dove: [I moduli e le primitive di ciascuno],
    verifica: [Dalla lettura del codice.],
    cosa: [Non hanno un hook l'inizio e la fine di una ricerca incrementale, il mark che si accende e si spegne, un tema applicato, le segnalazioni di un file cambiate, una connessione remota aperta o persa, una tab rinominata o spostata, un buffer che diventa modificato.],
    effetto: [Ogni modulo che li segue li ricava da `post-command-hook`.],
    correzione: [Uno alla volta, quando un modulo li chiede: `isearch-mode-hook` e `isearch-mode-end-hook`, `activate-mark-hook` e `deactivate-mark-hook`, `enable-theme-functions`, `findings-changed-functions`, `remote-connection-functions`, `after-rename-tab-hook`, `first-change-hook`.],
  ),
  (
    id: "HOOK-16",
    gravita: "bassa",
    verificato: false,
    stato: "aperto",
    titolo: [`buffer-created-hook` gira anche per i buffer dei prompt, fatti a ogni domanda],
    breve: [`buffer-created-hook` per ogni prompt],
    dove: [`editor/buffers.rs` (`new_buffer_as`, `initialize_buffer`)],
    verifica: [Dalla lettura del codice, e dal commento di `project--claim-by-name`.],
    cosa: [Ogni buffer nuovo esegue `buffer-created-hook`, `major-mode-hook` e `after-change-major-mode-hook`, anche i prompt, gli elenchi e gli aiuti che nascono a ogni domanda. Ogni funzione deve scartarli dal ruolo, e la pagina dei modi non lo dice. Emacs non ha un hook di creazione, e i suoi buffer interni non eseguono hook (`INHIBIT-BUFFER-HOOKS`).],
    effetto: [Funzioni che lavorano per niente a ogni prompt, o che sbagliano su un buffer che non si aspettavano.],
    correzione: [Dirlo nella pagina dei modi; poi valutare se i buffer con il ruolo di prompt o di completamento debbano saltare gli hook dei buffer.],
  ),
  // ------------------------------------------------------------------ DOC
  (
    id: "DOC-1",
    gravita: "bassa",
    verificato: false,
    stato: "risolto",
    commit: "38f2223",
    titolo: [Commenti e docstring che descrivono un comportamento che non c'è più],
  ),
  (
    id: "DOC-2",
    gravita: "bassa",
    verificato: false,
    stato: "risolto",
    commit: "2ae6b6d",
    titolo: [Trappole latenti: `Debug` e `PartialEq` di `EditorState`],
  ),
  (
    id: "DOC-3",
    gravita: "bassa",
    stato: "risolto",
    commit: "f742701",
    titolo: [Lo script di build presume dove si trova la directory `target`],
  ),
  (
    id: "DOC-4",
    gravita: "bassa",
    stato: "risolto",
    commit: "10598fa",
    titolo: [Un test di prestazioni instabile e clippy che fallisce sui test],
  ),
  (
    id: "DOC-5",
    gravita: "bassa",
    verificato: true,
    stato: "risolto",
    commit: "2ae6b6d",
    titolo: [Il codice delle liste di risultati lascia un metodo morto, due `if` da unire e righe da formattare],
  ),
)

// ---------------------------------------------------------------------------
// Il documento
// ---------------------------------------------------------------------------

#let aperti = problemi.filter(p => p.stato == "aperto")
#let risolti = problemi.filter(p => p.stato == "risolto")
#let conta(g) = aperti.filter(p => p.gravita == g).len()
#let ordinati = aperti.sorted(key: p => (ordine-gravita.at(p.gravita), aree.position(a => a.sigla == area-di(p))))

#outline(depth: 2, indent: 1.2em)

= Che cosa contiene questo rapporto

Questo documento elenca i problemi trovati analizzando il codice di rsedit. È separato di proposito dal manuale di architettura, `architettura-editor.typ`. Il manuale descrive come il codice funziona e resta valido anche dopo una correzione; questo rapporto descrive dove il codice non fa ciò che dovrebbe. Quando un problema viene risolto, la sua scheda passa nell'appendice delle schede risolte, con il commit che lo ha risolto.

Ogni problema ha un identificativo stabile, formato dalla sigla dell'area e da un numero (`BUF-2`, `CMD-1`…), che si può citare in un commit o in una discussione; nel codice lo si cita solo in un `TODO(ID)`, e solo finché la scheda è aperta. Le schede sono generate da un'unica tabella di dati all'inizio del sorgente: per aggiungerne una, o per segnarne una come risolta, basta modificare quella tabella, e il riepilogo si aggiorna da solo.

== Le schede dell'interprete

Le schede delle aree LET (il lettore) e INT (il valutatore e la libreria di base) riguardano l'interprete, che da `6d30567` è il crate esterno `risp`. Sono passate nel rapporto del suo repository, `doc/rapporto-problemi.typ`, con gli stessi identificativi. Le schede di qui che vi rimandano lo dicono nel testo, per esempio «INT-2, nel rapporto di risp». rsedit usa la revisione di risp fissata nel suo `Cargo.lock`, oggi `b2d000b`: una scheda che risp risolve dopo quella revisione resta un difetto di rsedit finché la dipendenza non si aggiorna.

== Come leggere una scheda

Ogni scheda riporta:

- *Gravità*, secondo la scala qui sotto.
- *Dove*: i file e le funzioni, o i tipi, in cui sta il difetto. I percorsi senza prefisso sono relativi a `core/src/`; quelli che cominciano con `src/` riguardano la TUI e la GUI, quelli con `core/lisp/` i moduli Lisp.
- *Verifica*: «verificato» se il comportamento è stato riprodotto eseguendo il codice (il testo dice come, e su quale revisione), «dal codice» se la conclusione viene dalla sola lettura.
- *Cosa succede*, il meccanismo del difetto; *Come riprodurlo*, quando serve; *Effetto*, ciò che l'utente vede; *Correzione proposta*.

Tutte le schede dell'elenco sono aperte; le risolte sono nell'appendice.

#ref-table(
  columns: (2.2cm, 1fr),
  header: ([Gravità], [Significato]),
  [#etichetta-gravita("alta")], [L'editor termina, si blocca senza via d'uscita o perde dati; oppure un contenuto esterno può far eseguire azioni al terminale; oppure l'editor finisce in uno stato da cui si esce solo riavviando.],
  [#etichetta-gravita("media")], [Un comportamento sbagliato o un rallentamento di secondi in un uso realistico, senza perdita di dati.],
  [#etichetta-gravita("bassa")], [Casi limite, incoerenze, codice morto, commenti e documentazione superati.],
)

== Come è stato condotto l'esame

Il codice della revisione `08a853d` è stato letto per intero: l'interprete (allora `core/src/lisp`, ora il crate `risp`), la libreria dell'editor (`core/src`), la TUI (`src/`) e i moduli Lisp (`core/lisp`). Ogni comportamento sospetto è stato riprodotto, dove possibile, con piccoli programmi esterni che usano `rsedit_core` come una libreria:

- un *esecutore di scenari* che valuta espressioni Lisp, preme tasti attraverso il percorso reale dei tasti, attende i lavori di background e stampa buffer, area messaggi ed evidenziazioni della fotografia dello schermo;
- un *fuzzer delle primitive*, che chiama ciascuna delle 628 funzioni registrate (tranne quelle che toccano file o processi esterni) con 807 combinazioni di argomenti anomali (zero, negativi, 10#super[23], infinito, NaN, stringhe vuote e non ASCII, liste puntate, vettori, mappe, lambda), una volta su un buffer vuoto e una su un buffer con testo multiriga, caratteri non ASCII, tab, una regione attiva e finestre divise.

I fuzzer del lettore e delle forme speciali, che hanno trovato le schede dell'interprete, sono descritti nel rapporto di risp. Le misure di tempo sono state prese con build di release su una macchina condivisa, quindi vanno lette come ordini di grandezza.

=== La verifica sulla revisione `3d846f1`

Ogni scheda è stata poi verificata sulla revisione `3d846f1`. Il codice che descrive è stato riletto, e la storia di git ha detto quale commit lo ha cambiato. Dove la scheda dice «verificato», la riproduzione è stata eseguita di nuovo, con lo stesso esecutore di scenari o con due editor veri in un terminale virtuale. Le misure di tempo e di memoria non sono state ripetute dove il codice misurato non è cambiato, e la scheda lo dice. Il campo *Dove* nomina ora file e funzioni, non righe.

Delle 51 schede di rsedit, 11 sono risolte. Sette lo sono in parte e restano aperte con il testo aggiornato a ciò che manca: BUF-1, CMD-1, CMD-3, CMD-6, MIN-3, FIL-5 e DOC-1. La verifica ne ha trovate quattro nuove: AVV-6, BKG-2, RIC-7 e DOC-5. Le schede trovate dopo, nei passi della documentazione che riscrivono il codice, dicono nella verifica dove sono state riprodotte, o che vengono dalla lettura del codice: RIC-8, BUF-4, CMD-7, CMD-8, BKG-3, SHL-5, MIN-4, RIC-9, MIN-5, FIL-6, SIN-7, SIN-8, SIN-9, AVV-7, AVV-8, GUI-1 e CMD-9. RIC-10 è stata trovata, con un test, mentre si correggeva la visita dei risultati per la directory di lavoro, e risolta nello stesso commit: è tra le risolte. Così CMD-10, trovata con un test mentre si correggeva CMD-9: il confronto sul testo intero metteva una `a` scritta davanti a un'altra `a` dopo di essa, e `.` la ripeteva tanti caratteri più avanti; una sessione che non aveva scritto nulla, come `cw` ed Esc, risultava cambiata alla fine del buffer, e `.` portava il cursore lì. Anche AVV-9 è venuta dopo, ed è stata risolta con un test che riproduce il panic, su Unix: è tra le risolte. BUF-5, CMD-11, CMD-12, CMD-13, RIC-11, SHL-6 e REM-3 sono il lavoro rimandato quando si sono scritte le tab e le tab dei progetti: ciò che non fanno ancora, dalla lettura del codice, da un test o, per BUF-5, dalla misura della suite dell'editor.

Le schede HOOK vengono da un'analisi degli hook sulla revisione `93b48f4`, confrontata con ciò che Emacs offre: tutte dalla lettura del codice. HOOK-1 è stata risolta nello stesso commit che le ha aperte, perché era la sola pagina della documentazione in contrasto con il codice; HOOK-2…HOOK-5 sono la prima fase del piano degli hook, le altre restano aperte.

== Riepilogo

#let n-alta = conta("alta")
#let n-media = conta("media")
#let n-bassa = conta("bassa")

#if aperti.len() == 0 [
  #key[Non è aperto *nessun problema*: tutti i #risolti.len() trovati sono stati risolti dopo l'analisi, e sono nell'appendice.]
] else [
  #key[Sono aperti *#aperti.len() problemi*: *#n-alta di gravità alta*, #n-media di gravità media e #n-bassa di gravità bassa; #aperti.filter(p => p.verificato).len() sono stati riprodotti eseguendo il codice. Altri #risolti.len() sono stati risolti dopo l'analisi, e sono nell'appendice.]
]

Non restano problemi di gravità alta: dei quattro trovati, due riguardavano il terminale, che un file poteva comandare (#link(<TUI-1>)[TUI-1]) e che un panic o un errore lasciavano in raw mode (#link(<TUI-2>)[TUI-2]), e due facevano perdere lavoro senza dirlo, un salvataggio fallito (#link(<FIL-1>)[FIL-1]) e due prompt aperti insieme (#link(<MIN-1>)[MIN-1]). Le tre correzioni trasversali che l'analisi proponeva ci sono, nell'editor: nel WorkManager un panic ritira solo il lavoro che l'ha causato (#link(<BKG-1>)[BKG-1]), una guardia ripristina il terminale (#link(<TUI-2>)[TUI-2]), e le larghezze guidate dall'utente hanno un limite, mentre i conteggi si fermano al bordo del buffer (#link(<CMD-3>)[CMD-3]). Il limite manca ancora nell'interprete (INT-2 e INT-13, nel rapporto di risp).

#if aperti.len() > 0 [La tabella seguente elenca i problemi aperti, dal più grave; l'identificativo rimanda alla scheda.]

#if aperti.len() > 0 {
  set text(size: 8.5pt)
  show: codice-relativo
  ref-table(
    columns: (1.35cm, 1fr, 1.45cm, 1.6cm),
    header: ([ID], [Problema], [Gravità], [Verifica]),
    ..ordinati.map(p => (
      link(label(p.id))[#p.id],
      p.breve,
      etichetta-gravita(p.gravita),
      etichetta-verifica(p.verificato),
    )).flatten(),
  )
}

#{
  let righe = aree.map(a => {
    let qui = aperti.filter(p => area-di(p) == a.sigla)
    (
      [#a.sigla],
      a.nome,
      [#qui.filter(p => p.gravita == "alta").len()],
      [#qui.filter(p => p.gravita == "media").len()],
      [#qui.filter(p => p.gravita == "bassa").len()],
      [#risolti.filter(p => area-di(p) == a.sigla).len()],
    )
  })
  figure(
    ref-table(
      columns: (1.2cm, 1fr, 1.2cm, 1.2cm, 1.2cm, 1.4cm),
      header: ([Area], [Descrizione], [Alta], [Media], [Bassa], [Risolte]),
      ..righe.flatten(),
    ),
    caption: [I problemi aperti per area e gravità, e quelli risolti],
  )
}

// Le schede aperte, area per area.
#for a in aree {
  let qui = aperti.filter(p => area-di(p) == a.sigla)
  heading(level: 1)[#a.nome]
  if qui.len() == 0 [Nessuna scheda aperta: quelle dell'area sono tra le risolte.]
  for p in qui {
    scheda(p)
  }
}

= Appendici

== Le schede risolte

Le schede risolte dopo l'analisi, con il commit che le ha risolte. Il testo completo di ciascuna sta nella storia di git di questo file; che cosa è cambiato, e perché, nel messaggio del commit.

#{
  set text(size: 8.5pt)
  show: codice-relativo
  let ordine = risolti.sorted(key: p => (aree.position(a => a.sigla == area-di(p)), int(p.id.split("-").at(1))))
  ref-table(
    columns: (1.35cm, 1fr, 1.45cm, 1.7cm),
    header: ([ID], [Problema], [Gravità], [Risolto in]),
    ..ordine.map(p => (
      [#metadata(p.id)#label(p.id)#p.id],
      p.titolo,
      etichetta-gravita(p.gravita),
      raw(p.commit),
    )).flatten(),
  )
}

== Differenze da Emacs che non sono difetti

Alcuni comportamenti differiscono da Emacs per scelta, o comunque senza produrre risultati sbagliati. Sono elencati qui perché chi conosce Emacs non li scambi per errori. Quelle dell'interprete sono nel rapporto di risp.

- Le espressioni regolari usano la sintassi del crate `regex` di Rust, non quella di Emacs. `\(` è una parentesi letterale e i gruppi si scrivono `( )`. Non esistono lookaround né riferimenti all'indietro, ed è proprio ciò che garantisce un tempo lineare.
- Le liste di risultati, le ricerche e le sostituzioni non tornano mai all'inizio da sole: quando la lista finisce lo dicono, come scelta esplicita di progetto.

== Parti esaminate e trovate solide

Nell'analisi queste parti sono state esercitate di proposito sui casi limite senza trovare problemi:

- lo scanner delle espressioni bilanciate (`modes/sexp.rs`): stringhe con escape alla fine del buffer, parentesi sbilanciate in entrambe le direzioni, letterali carattere, lifetime di Rust, stringhe raw, commenti a blocco annidati, commenti che contengono parentesi. Fuori da questi casi, più tardi, le verifiche hanno trovato #link(<SIN-6>)[SIN-6] e #link(<SIN-8>)[SIN-8];
- la ricerca incrementale: parentesi letterali, espressioni non valide, cancellazione, ricerca fallita e ripresa dopo il fallimento;
- kill e yank, compreso `M-y`, e le macro di tastiera (con il limite alla ricorsione delle macro);
- `kill-buffer` di un buffer mostrato in due finestre, la chiusura dell'unica finestra, la chiusura di `*scratch*`;
- la sostituzione `a` → `aa`, che termina;
- i comandi di modifica ai bordi del buffer;
- `delete-file` sui link simbolici a directory, che cancella il link e non il contenuto della directory di destinazione;
- l'uscita con buffer non salvati: dopo un salvataggio fallito il buffer resta segnato come modificato e l'editor chiede conferma prima di uscire.
