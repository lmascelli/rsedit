#import "style.typ": *

#show: preamble.with(
  title: "Le tab",
  subtitle: [Aree di lavoro separate nello stesso editor: finestre, buffer, shell e variabili per tab --- progetto],
)

#set text(lang: "it")

// Le figure disegnano il codice in linea piccolo, come nel manuale.
#let canvas = canvas.with(code-size: 7.4pt)
// Nelle celle strette il testo giustificato apre spazi enormi tra le parole.
#show table: set par(justify: false)
// Ogni figura è un disegno, anche quando nomina del codice.
#set figure(kind: image)
// Un blocco di codice non si spezza tra due pagine.
#show raw.where(block: true): it => block(breakable: false, it)

// Un rimando al manuale per sviluppatori, per etichetta.
#let manuale(etichetta) = text(size: 0.9em, fill: dim)[(manuale, #raw("<" + etichetta + ">"))]
// Un rimando al manuale dell'interprete, nel repository risp.
#let interprete(etichetta) = text(size: 0.9em, fill: dim)[(manuale dell'interprete, #raw("<" + etichetta + ">"))]

// Una cella disegnata di uno schermo: un rettangolo con il suo testo.
#let cella(x, y, w, h, corpo, fill: white, size: 7pt) = place(
  dx: x,
  dy: y,
  rect(width: w, height: h, fill: fill, stroke: 0.5pt + dim, inset: (x: 3pt, y: 2pt))[
    #set text(size: size)
    #set par(justify: false)
    #corpo
  ],
)

#outline(depth: 2, indent: auto)

// ===========================================================================
= In breve <in-breve>
// ===========================================================================

Questo è il progetto di una funzione che non c'è ancora: le tab. Una tab è
un'area di lavoro. Ha le sue finestre, l'elenco dei suoi buffer, la sua
shell, le sue uscite di compilazione e di ricerca, la sua directory e i suoi
valori delle variabili che un modulo dichiara della tab. Si passa da una tab
all'altra con un tasto, e ognuna si ritrova come la si era lasciata. Il modulo
dei progetti ne fa una per progetto: lì `C-x b` offre i buffer di quel lavoro,
`M-x eshell` apre la sua shell, `M-g n` percorre la sua compilazione, e il
completamento cerca le parole solo nei suoi buffer. Come vuole
`documentazione.typ` per ciò che non è ancora scritto, il documento dice i
mattoni che usa e ciò che manca al nucleo; quando il codice ci sarà, ciò che
resta valido passerà nei manuali e il progetto si toglierà.

Le tab stanno nel nucleo, non in un modulo Lisp come il `tab-bar.el` di Emacs:
solo il nucleo vede nascere, cambiare nome e chiudersi ogni buffer, sa per
quale lavoro gira un calcolo di sfondo e compone lo schermo. La separazione
delle variabili scende ancora più in basso, nell'interprete: `risp` impara a
chiedere all'host il valore di una variabile «di contesto», senza sapere che
cosa sia una tab (@interprete).

#key[
  *Le regole, in sei righe.*
  + *Una tab è un'area di lavoro, non solo una disposizione di finestre.*
    Tiene le finestre, l'elenco dei buffer, i buffer dedicati, la directory, i
    risultati di `next-error` e i valori delle variabili della tab.
  + *I buffer restano uno solo.* La tabella dei buffer è una, con nomi unici:
    una tab elenca dei buffer, e un buffer può stare in più tab.
  + *In una tab si entra nascendo o facendosi guardare.* Un buffer entra nella
    tab per cui nasce e in quella in cui lo si guarda; ne esce quando si
    chiude, o quando lo si toglie.
  + *Ogni calcolo sa per quale tab lavora.* Come per la directory di ambito:
    una compilazione partita in una tab finisce in quella tab, anche se nel
    frattempo se ne guarda un'altra.
  + *L'interprete separa i valori, l'editor dice il contesto.* Una variabile
    della tab si legge e si scrive come le altre, e ogni tab ha il suo valore.
  + *Con una tab sola l'editor è quello di oggi.* La barra non si vede, `C-x b`
    offre ogni buffer, i nomi dei buffer non cambiano.
]

Chi usa l'editor vedrà questo:

```text
C-x t 2              una tab nuova, con il buffer in cui si è
C-x t o, C-<tab>     la tab dopo; C-x t O, C-S-<tab> quella prima
C-x t RET            una tab per nome, o una nuova con quel nome
C-x t r, C-x t 0     rinomina la tab; la chiude, e i buffer restano
C-x b                i buffer di questa tab; C-u C-x b tutti
M-x eshell           la shell di questa tab: ogni tab ha la sua
C-c c, M-!, M-s g    l'uscita di questa tab, non quella dell'ultima
M-g n                i risultati di questa tab
C-x p p              con project-tab-mode, il progetto nella sua tab
```

== Dove starà che cosa <dove>

I percorsi sono relativi a `core/src/`, come nel manuale.

#ref-table(
  columns: (5.1cm, 1fr),
  header: ([Percorso], [Contenuto]),
  [`managers/tabs.rs` (nuovo)], [Il compartimento `Tabs`: le tab nell'ordine della barra, quella scelta, i nomi, e per ogni tab la directory, i risultati e i valori delle variabili della tab (@compartimento).],
  [`managers/buffers.rs`], [Per ogni tab i buffer che elenca, dal più recente, e i suoi buffer dedicati (@appartenenza, @dedicati).],
  [`managers/windows.rs`], [Gli alberi delle finestre delle tab nascoste, accanto a quello in vista (@finestre-tab).],
  [`editor/tabs.rs` (nuovo)], [La metà della facciata di `Tabs`: creare, scegliere, chiudere una tab; la tab di contesto e la sua guardia, `TabScope` (@contesto).],
  [`ui/tab_bar.rs` (nuovo)], [`TabId` e la barra: le etichette e le loro colonne, composte per la fotografia (@barra).],
  [`primitives/tabs.rs` (nuovo)], [Le primitive delle tab, dei loro buffer e delle loro variabili (@superficie).],
  [`screen/snapshot.rs`, `screen/mod.rs`], [La barra sul filo; `SCREEN_PROTOCOL` passa a 2 (@filo).],
  [`../../src/tui/`, `../../src/gui/`], [Disegnano la riga della barra.],
  [`../lisp/features/tabs.lisp` (nuovo)], [I comandi e i tasti `C-x t`, la scelta per nome, i comandi «in un'altra tab» (@comandi).],
  [`buffer-list.lisp`, `completion-at-point.lisp`, `menus.lisp`, `eshell.lisp`, `compile.lisp`, `project.lisp`, `vim.lisp`], [I cambiamenti di @moduli e @progetto-tab.],
  [`risp`: `environment.rs`, `context.rs`, `eval.rs`, `base/`], [Le variabili di contesto: la loro tabella nella radice, due metodi di `LispContext`, `default-value` e `set-default` (@interprete).],
)

// ===========================================================================
= I mattoni che ci sono <mattoni>
// ===========================================================================

Il nucleo ha già quasi tutto ciò che le tab chiedono. Manca il posto in cui
tenerle, e manca che il nucleo, nei pochi punti in cui conta, si chieda «per
quale tab».

#ref-table(
  columns: (5.4cm, 1fr),
  header: ([Mattone], [Che cosa dà alle tab]),
  [I compartimenti e le loro regole #manuale("regole-compartimenti")], [Un posto per ogni fatto, sotto il suo lock, con la sua invariante. Una tab è un fatto nuovo; le sue parti che riguardano finestre e buffer stanno nei compartimenti che già li tengono.],
  [L'albero delle finestre, il focus e `follow_focus` #manuale("finestre")], [Una disposizione di finestre è già un valore, `LayoutNode` più il focus: metterla da parte e riprenderla è ciò che fa una tab. Il punto di una finestra senza focus è un marcatore, che segue le modifiche anche mentre la tab è nascosta.],
  [La tabella dei buffer, `current` e i recenti #manuale("compartimenti")], [Un buffer per nome; `rename` e `remove` aggiornano nello stesso passo ciò che lo nomina. Le liste delle tab sono altre liste di nomi, tenute allo stesso modo.],
  [La directory di ambito e `with-directory` #manuale("directory-di-lavoro")], [Un `thread_local` che un lavoro Lisp, una callback dovuta, un processo dialogante e un completamento che risponde tardi catturano quando nascono e rimettono quando girano. La tab di contesto fa la stessa strada, negli stessi quattro posti.],
  [I ruoli dei buffer #manuale("ruoli")], [Dicono quali buffer sono di passaggio: un prompt e una lista di completamenti non entrano in nessuna tab.],
  [I buffer dei risultati e `next-error` #manuale("risultati")], [Il buffer che `M-g n` percorre è uno, `current_results`: ne basta uno per tab.],
  [I buffer rivendicati dal progetto #manuale("mod-project")], [`*NOME-eshell*` e `*NOME-compile*`: un progetto ha già la sua shell e la sua uscita, e una tab di progetto le eredita.],
  [Gli hook per nome #manuale("modi")], [`buffer-created-hook`, `after-rename-buffer-hook`, `after-close-hook`, aggiunti con `add-hook` e un modo nil: gli hook delle tab hanno la stessa forma, funzioni senza argomenti e ciò che serve in variabili.],
  [La fotografia e l'area messaggi #manuale("snapshot")], [Le finestre si compongono già in un rettangolo che il frame accorcia, oggi in basso per l'area messaggi; la barra lo accorcia in alto.],
  [I valori tenuti nella sessione #manuale("memoria")], [Dove salvare, più avanti, le tab da riaprire (@domande).],
)

Ciò che manca al nucleo:

- un posto per le tab, con le regole che lo tengono coerente (@modello);
- le liste dei buffer di ogni tab, e i punti in cui un buffer vi entra e ne
  esce (@appartenenza);
- i buffer dedicati: la shell, l'uscita di un comando, una ricerca di una tab,
  trovati per chiave e non per nome (@dedicati);
- la tab per cui gira un calcolo, catturata come la directory di ambito
  (@contesto);
- le variabili della tab, che chiedono all'interprete un passo che oggi non ha
  (@variabili, @interprete);
- la barra, il cambio delle finestre e i tasti (@schermo, @comandi).

// ===========================================================================
= Che cos'è una tab <modello>
// ===========================================================================

Una tab ha:

- un numero, `TabId`, che non torna mai, come quello di una finestra: è ciò
  che il Lisp tiene in mano;
- un nome, unico tra le tab: quello dato quando nasce --- dall'utente, o dal
  modulo dei progetti, che le dà il nome del progetto --- oppure il più piccolo
  numero libero, `"1"`, `"2"`, …; si cambia con `C-x t r`;
- un posto nella barra;
- le sue finestre: un albero e il suo focus;
- i suoi buffer: una lista, dal più recente;
- i suoi buffer dedicati, per chiave;
- una directory, che può mancare;
- il buffer dei risultati che `next-error` percorre;
- i valori delle variabili della tab.

L'editor ha sempre almeno una tab, quella con cui parte, `"1"`. Una sola è
#emph[scelta]: quella le cui finestre sono sullo schermo.

== Dove sta ciascun pezzo <pezzi>

Una tab non è una struttura in un compartimento solo: ogni pezzo va nel
compartimento della cui invariante fa parte.

#figure(
  canvas(height: 6.3cm)[
    #group(0.1cm, 0.4cm, 5.1cm, 5.0cm, [`Tabs` (nuovo)])
    #node(2.65cm, 1.3cm, 4.6cm, 0.95cm, [le tab nell'ordine della barra,\ la scelta, le scelte recenti])
    #node(2.65cm, 2.75cm, 4.6cm, 0.95cm, [per tab: nome, directory,\ risultati di `next-error`])
    #node(2.65cm, 4.2cm, 4.6cm, 0.95cm, [per tab: i valori delle\ variabili della tab])

    #group(5.55cm, 0.4cm, 5.1cm, 5.0cm, [`Windows`])
    #node(8.1cm, 1.3cm, 4.6cm, 0.95cm, [l'albero in vista\ e il suo focus], fill: paper)
    #node(8.1cm, 2.75cm, 4.6cm, 0.95cm, [per tab nascosta:\ il suo albero, il suo focus])
    #node(8.1cm, 4.2cm, 4.6cm, 0.95cm, [del frame: flottanti,\ trascinamento, ultimo clic], fill: paper)

    #group(11.0cm, 0.4cm, 5.1cm, 5.0cm, [`Buffers`])
    #node(13.55cm, 1.3cm, 4.6cm, 0.95cm, [la tabella, `current`,\ i recenti di tutti], fill: paper)
    #node(13.55cm, 2.75cm, 4.6cm, 0.95cm, [per tab: i buffer che elenca,\ dal più recente])
    #node(13.55cm, 4.2cm, 4.6cm, 0.95cm, [per tab: i buffer dedicati,\ per chiave])

    #note(0.2cm, 5.75cm)[Le caselle colorate ci sono già, le bianche sono nuove. Le parti si legano per `TabId`, e nessun compartimento ne raggiunge un altro: le mette insieme la facciata.]
  ],
  caption: [
    Lo stato di una tab, diviso tra tre compartimenti. `Windows` e `Buffers`
    tengono i pezzi che nominano finestre e buffer, perché il loro lock è
    quello sotto cui una rinomina o una chiusura li aggiorna.
  ],
)

#ref-table(
  columns: (3.6cm, 3.1cm, 1fr),
  header: ([Pezzo], [Compartimento], [Perché lì]),
  [ordine, nomi, scelta, directory, risultati, valori delle variabili], [`Tabs` (nuovo)], [Fatti della tab che non nominano finestre o buffer da tenere allineati. I risultati sono il nome di un buffer, che si controlla quando lo si usa, come oggi `current_results`.],
  [l'albero delle finestre e il suo focus], [`Windows`], [Un buffer rinominato o chiuso si ripunta in ogni albero nello stesso passo che oggi ripunta quello in vista; gli id delle finestre restano unici in tutto l'editor.],
  [i buffer elencati, dal più recente, e i dedicati], [`Buffers`], [Nominano buffer della tabella: `rename` e `remove` li aggiornano sotto lo stesso lock, come `current`. Una lista tenuta altrove nominerebbe, per un momento, un buffer che non c'è più.],
)

== Il compartimento `Tabs` <compartimento>

```rust
pub struct Tabs<B: BufferTrait> {
    tabs: Vec<Tab<B>>,      // nell'ordine della barra
    selected: TabId,
    recent: Vec<TabId>,     // le scelte, dalla più recente
    next_id: usize,
    bar: Vec<BarCell>,      // le colonne che l'ultima barra ha dato a ogni tab
}

pub struct Tab<B: BufferTrait> {
    id: TabId,
    name: String,
    directory: Option<String>,
    results: Option<String>,
    locals: HashMap<String, ELispExp<B>>,
}
```

L'invariante: la lista non è mai vuota, `selected` nomina una tab della lista,
due tab non hanno lo stesso nome, e un id non torna. Le operazioni rispondono
con verdetti, come quelle delle finestre: `add` rifiuta un nome già usato;
`remove` non toglie l'ultima tab e, se toglie quella scelta, sceglie la più
recente delle altre e lo dice (`TabRemoved::Reselect(id)`), perché il cambio di
finestre che ne segue è della facciata. `rename`, `move_to`, la directory, i
risultati e i valori delle variabili sono scritture di un campo.

Il compartimento segue le regole di tutti #manuale("regole-compartimenti"):
conserva valori Lisp, i valori delle variabili, e non li valuta, come `Modes`;
non raggiunge `Windows` né `Buffers`; non fa nulla di lento. Nell'ordine dei
lock #manuale("ordine-lock") è una foglia: si prende da solo, e nessun altro
lock si prende mentre lo si tiene. Lo prendono la facciata, la tab di contesto
e i due metodi con cui l'interprete chiede i valori delle variabili
(@contesto-editor), sempre per una domanda breve.

// ===========================================================================
= I buffer di una tab <appartenenza>
// ===========================================================================

Ogni tab ha una lista di nomi di buffer, dal più recente: dice quali buffer la
tab elenca, e in che ordine. Sta in `Buffers`, accanto ai recenti di tutti, e
cambia in questi momenti.

#ref-table(
  columns: (5.0cm, 1fr),
  header: ([Quando], [Che cosa cambia]),
  [Un buffer nasce], [Entra nella tab di contesto (@contesto), in fondo alla lista: è nato, ma nessuno l'ha ancora guardato. Non entrano i buffer di ruolo `prompt` e `completion`, che sono del frame.],
  [Diventa corrente per una visita: `switch-to-buffer`, un file aperto, il focus che passa a un'altra finestra], [Va in testa alla lista della tab scelta, ed entra se non c'era. `set-buffer` e `with-current-buffer`, che agiscono su un buffer senza mostrarlo (`bind_current`), non lo fanno entrare.],
  [Cambia nome], [Cambia nome in ogni lista e tra i dedicati, nello stesso passo di `Buffers::rename`.],
  [Si chiude], [Esce da ogni lista e dai dedicati, nello stesso passo di `Buffers::remove`.],
  [`tab-remove-buffer`], [Esce dalla lista di una tab, e resta aperto e nelle altre.],
  [`tab-add-buffer`], [Entra nella lista di una tab senza farsi vedere: lo fa il modulo dei progetti.],
  [La tab si chiude], [La sua lista e i suoi dedicati se ne vanno; i buffer restano, nelle altre tab che li elencano o in nessuna.],
)

Un buffer che nessuna tab elenca è un #emph[orfano]: c'è, `all-buffer-names`
lo vede, `C-u C-x b` lo offre, e guardarlo lo fa entrare nella tab in cui lo si
guarda. Con una tab sola gli orfani non nascono: ogni buffer nasce nell'unica
tab, e ne esce solo chiudendosi o se lo si toglie a mano.

Nel codice la regola si vede nelle firme: `Buffers::insert`, `make_current` e
`remove` ricevono la tab. Il compilatore trova così ogni punto in cui un
buffer nasce o si visita, senza un elenco da tenere a mano; il ruolo, che si dà
prima che il buffer entri nella tabella #manuale("ruoli-creazione"), dice a
`insert` quali buffer non entrano.

#ref-table(
  columns: (4.6cm, 1fr),
  header: ([Chi chiede], [Che cosa ottiene]),
  [`all-buffer-names`], [Tutti i buffer, come oggi. I moduli lo usano in una trentina di posti per sapere se un buffer c'è ancora: quella domanda non dipende dalla tab.],
  [`tab-buffer-names` (nuova)], [I buffer di una tab, dal più recente: per le liste che si offrono a una persona --- `C-x b`, `C-x C-b`, il menu Buffers, il completamento dei nomi e delle parole.],
  [`other-buffer`], [Il più recente della tab scelta, il buffer in cui si era: il default di `C-x b`.],
  [Il successore di un buffer chiuso], [Il più recente della lista della tab, salvo il minibuffer; se la tab non ne ha, il più recente di tutti; poi `*scratch*`.],
)

== Chiudere un buffer <chiudere-buffer>

`close_buffer` oggi ripunta ogni finestra affiancata che mostrava il buffer
chiuso verso il più recente dei sopravvissuti. Con le tab lo fa in ogni albero,
e ogni albero riceve il successore della sua tab: le finestre in vista il più
recente della tab scelta, quelle di una tab nascosta il più recente di quella
tab. I successori si calcolano prima di prendere `windows`, una mappa da
`TabId` a nome, come oggi se ne calcola uno: la porta di un compartimento non
richiama la facciata #manuale("coppie"). La copia del salvataggio automatico,
il punto ricordato e l'hook `after-close-hook` restano come sono.

== I buffer dedicati <dedicati>

Ci sono buffer che una tab vuole suoi: la shell, l'uscita dei comandi e delle
compilazioni, le ricerche. Oggi hanno un nome fisso --- `*eshell*`,
`*Shell Output*`, `*Grep*`, `*Occur*` --- e quindi sono uno per editor: una
compilazione in un progetto cancella l'uscita di quella di un altro.

Una tab può #emph[dedicare] un buffer a una chiave. `(tab-buffer 'eshell)`
rende il buffer che la tab ha dedicato alla chiave `eshell`, o nil;
`(tab-buffer-create 'eshell "*eshell*" :mode 'eshell-mode)` lo rende, e se non
c'è lo crea con `buffer-create` sotto un nome libero fatto da quello dato:

- il nome dato, se è libero: con una tab sola i nomi sono quelli di oggi;
- altrimenti il nome della tab tra parentesi angolari, `*eshell*<rsedit>`;
- altrimenti il primo libero tra `*eshell*<rsedit><2>`, `<3>`, ….

I moduli trovano il buffer per chiave, mai per nome. Il nome serve a chi
legge: un buffer rinominato resta dedicato, uno chiuso libera la chiave, e la
volta dopo `tab-buffer-create` ne fa un altro. La mappa da chiave a nome sta in
`Buffers`, accanto alle liste, perché `rename` e `remove` la tengano giusta.

#ref-table(
  columns: (2.9cm, 3.6cm, 1fr),
  header: ([Chiave], [Nome di base], [Chi la usa]),
  [`eshell`], [`*eshell*`], [`M-x eshell`: la shell della tab (@moduli)],
  [`shell-output`], [`*Shell Output*`], [`shell-command-start` senza un buffer, e quindi `M-!` e `compile`, che oggi lo condividono],
  [`grep`], [`*Grep*`], [la ricerca nei file, da Rust (`open_results`)],
  [`occur`], [`*Occur*`], [occur, da Rust (`open_results`)],
)

Restano di tutto l'editor i buffer che non lavorano per una tab: `*scratch*`,
`*Messages*`, il log, `*Help*`, `*Manual*`, la lista dei buffer, dei temi,
delle segnalazioni e delle connessioni, `*dired*`. Entrano nelle tab in cui li
si guarda, come ogni buffer.

// ===========================================================================
= La tab di contesto <contesto>
// ===========================================================================

Il nucleo si chiede «quale tab» in pochi punti: dove entra un buffer che nasce,
quali risultati percorre `next-error`, in quale directory legge i nomi un
buffer che non ne ha una, che valore ha una variabile della tab. La risposta è
la #emph[tab di contesto]: quella per cui il codice sta lavorando. Di solito è
la scelta. Non sempre: una compilazione partita nella tab A continua mentre si
guarda B, e quando la sua uscita arriva le callback devono lavorare per A.

Il meccanismo è quello della directory di ambito #manuale("directory-di-lavoro").
`SCOPED_TAB` è un `thread_local` di `editor/tabs.rs`; `(with-tab TAB FUNCTION)`
lo imposta con una guardia, `TabScope`, che rimette ciò che c'era anche dopo un
errore o un panic, così le chiamate si annidano. `context_tab()` risponde con la
tab di ambito se c'è ancora, altrimenti con la scelta. La catturano, quando
nascono, e la rimettono intorno a ogni loro giro gli stessi quattro posti che
catturano la directory:

#ref-table(
  columns: (5.2cm, 1fr),
  header: ([Dove], [Che cosa ne segue]),
  [`LispJob` (`primitives/lisp_job.rs`)], [Ogni passo e la fine di un lavoro di `background-call` girano per la tab in cui il lavoro è nato.],
  [`owe_callback`, `run_owed_callbacks` (`editor/background.rs`)], [Una callback chiesta da un lavoro di sfondo gira per la tab di chi l'ha chiesta #manuale("callback-dovute"): le segnalazioni di `compile` vengono dall'uscita della tab in cui è partito.],
  [`add_dialogue` (`editor/processes.rs`)], [La funzione di un processo dialogante --- la shell di eshell, un server LSP --- gira per la tab in cui il processo è partito #manuale("processi-dialoganti").],
  [`Asking` (`primitives/completion.rs`)], [Le sorgenti di completamento che rispondono dopo il ritorno cercano nella tab del prompt.],
)

Una tab catturata che nel frattempo si è chiusa vale come la scelta: ciò che
nasce entra lì. Non vedono la tab di ambito, come non vedono la directory, un
thread di `spawn`, che è del linguaggio, un hook e la risposta a un prompt:
lavorano per la scelta, che per la risposta a un prompt è quella in cui la
domanda è stata fatta, perché con un prompt aperto la tab non cambia
(@cambio).

#figure(
  canvas(height: 6.7cm)[
    #lane(1.6cm, 0.1cm, 6.6cm, [utente], w: 2.2cm)
    #lane(6.4cm, 0.1cm, 6.6cm, [thread dei comandi], w: 3.4cm, fill: accent.lighten(85%))
    #lane(12.6cm, 0.1cm, 6.6cm, [esecutore], w: 2.6cm, fill: accent.lighten(85%))

    #msg(1.6cm, 6.4cm, 1.45cm, [`C-c c` nella tab A])
    #self-msg(6.4cm, 1.75cm, [`compile` gira per A: l'uscita,\ i risultati, `compilation--buffer`])
    #msg(6.4cm, 12.6cm, 2.95cm, [il lavoro nasce con la tab A])
    #msg(1.6cm, 6.4cm, 3.65cm, [`C-x t o`: si vede B])
    #msg(12.6cm, 6.4cm, 4.35cm, [un passo: la callback dovuta, per A], dash: "dashed")
    #self-msg(6.4cm, 4.65cm, [`compilation--follow` gira per A:\ legge l'uscita di A, non quella di B])
    #msg(1.6cm, 6.4cm, 6.0cm, [`M-g n` in B: i risultati di B])
  ],
  caption: [
    Una compilazione che lavora per una tab nascosta. Il lavoro nasce con la
    tab A, e ogni sua callback dovuta la porta, come porta la directory:
    mentre si guarda B, `compilation--follow` legge il `compilation--buffer`
    di A e riferisce le segnalazioni della sua uscita. `M-g n`, premuto in B,
    percorre i risultati di B. In azzurro i thread.
  ],
)

== La directory della tab <directory-tab>

Oggi `default_directory` guarda la directory di ambito, poi quella propria del
buffer, poi la cartella del suo file, poi quella dell'editor. Con le tab, prima
di quella dell'editor guarda quella della tab di contesto, se ne ha una. Una
tab di progetto ha la radice: `*scratch*` e i buffer senza file né directory
propria, guardati lì, leggono i nomi dalla radice. Un buffer di file continua a
leggerli accanto al suo file, e la decisione «La cartella del file, anche nei
progetti» del manuale resta com'è. `new_buffer_as` dà ancora a un buffer nato
senza file la directory del momento, che in una tab di progetto, da
`*scratch*`, è la radice. `tab-directory` e `set-tab-directory` la leggono e la
scrivono.

== I risultati della tab <risultati-tab>

`current_results` esce dalla facciata e diventa `Tab::results`. `results-put`,
occur e la ricerca nei file scrivono quelli della tab di contesto; `next-error`
percorre quelli della scelta, che per un comando è la stessa. Una ricerca o una
compilazione partita in A dà ad A i suoi risultati, e le righe che arrivano
mentre si guarda B vanno nel buffer di A: il `M-g n` di B percorre ancora i
risultati di B.

// ===========================================================================
= Le variabili della tab <variabili>
// ===========================================================================

Un modulo ha uno stato, e una parte di quello stato è di un lavoro: la
compilazione più recente di `compile` (`compilation--buffer`), ciò che il suo
lettore ha già riferito, la shell che eshell ha aperto per ultima. Con le tab
quello stato deve essere uno per tab. Senza un aiuto, ogni variabile così
andrebbe riscritta come un dato tenuto a mano per tab, in ogni punto che la
legge. Con le variabili della tab basta una riga:

```lisp
(defvar compilation--buffer nil "The output of the newest build.")
(make-variable-tab-local 'compilation--buffer)
```

Da lì `compilation--buffer` si legge e si scrive come prima, e ogni tab ne ha
il suo valore. La regola è quella delle variabili che Emacs fa locali al
buffer con `make-variable-buffer-local`, con la tab al posto del buffer.

#ref-table(
  columns: (4.8cm, 1fr),
  header: ([Operazione], [Che cosa fa]),
  [`(make-variable-tab-local 'x)`], [Da ora `x` è della tab, in ogni tab e per sempre. Il valore che aveva diventa il valore comune.],
  [leggere `x`], [Vince un legame lessicale, un `let` o un parametro; poi il valore della tab di contesto, se ne ha uno suo; poi il valore comune.],
  [`(setq x V)`], [Con un legame lessicale lo aggiorna; altrimenti dà a `x` il valore V nella tab di contesto, e solo lì.],
  [`(set-default 'x V)`, `(default-value 'x)`], [Scrivono e leggono il valore comune, che vale in ogni tab senza un valore suo.],
  [`defvar`, `defconst`], [Danno il valore comune, come in Emacs.],
  [una tab nuova], [Non ha valori suoi: legge quelli comuni.],
  [`(tab-local-value 'x TAB)`, `(set-tab-local-value 'x V TAB)`], [Il valore di un'altra tab, senza entrarvi.],
  [`(kill-tab-local-variable 'x)`], [La tab torna al valore comune.],
  [`(tab-local-variable-p 'x)`], [Se la tab ha un valore suo.],
  [`let`], [Resta lessicale: lega per il codice scritto dentro, come per ogni variabile #interprete("scope").],
)

== Nell'interprete: le variabili di contesto <interprete>

`risp` ha uno scope lessicale e nessuna variabile locale, né del buffer né di
altro #interprete("ambienti"). Una variabile globale si trova risalendo la
catena fino alla radice, che è la stessa per chiunque: una funzione definita
in un modulo legge le sue globali dalla radice, qualunque sia la tab. Il valore
di una tab non può quindi venire da un ambiente che l'editor mette intorno a un
comando, perché le funzioni non sono valutate in quello: deve venire dalla
ricerca stessa, quando arriva alla radice. È il solo punto in cui le tab
toccano l'interprete, e l'interprete non le vede: impara le #emph[variabili di
contesto], il cui valore dipende da un contesto che decide l'host.

- *La radice le tiene a parte.* I valori comuni delle variabili di contesto
  stanno in una tabella loro, accanto a quella delle variabili ordinarie;
  `Env::declare_contextual` vi sposta il legame di un nome. Ogni scrittura
  nella radice di un nome di contesto --- `set_root_variable`, o
  `set_variable` chiamata sulla radice --- va in quella tabella, così nessuna strada può creare un legame ordinario che
  la nasconda.
- *L'host dice il contesto.* `LispContext` ha due metodi in più, che per
  difetto non danno contesti: con loro le variabili di contesto sono globali
  come le altre, e un host che non ne vuole, come quelli dei test
  dell'interprete (`impl LispContext for Host {}`), non paga nulla.

```rust
/// Returns the value NAME, a context variable, has in the context of the
/// evaluation in progress, or `None` when the context gives it none.
fn context_value(&self, _name: &str) -> Option<LispExp<Self>> {
    None
}

/// Gives NAME, a context variable, VALUE in the context of the evaluation
/// in progress; false when there is none, and the common value is set.
fn set_context_value(&self, _name: &str, _value: LispExp<Self>) -> bool {
    false
}
```

- *La lettura.* Gli anelli lessicali, poi le variabili ordinarie della radice,
  come oggi. Solo se la ricerca non ha trovato nulla: se il nome è di
  contesto, il valore che l'host dà, altrimenti il valore comune. Una variabile
  ordinaria si trova prima della domanda e non paga nulla; una di contesto
  costa una ricerca mancata nella radice e la domanda all'host.
- *La scrittura.* `setq`, e i modificatori di liste come `add-to-list`,
  aggiornano un legame lessicale se c'è; altrimenti, per un nome di contesto,
  chiedono `set_context_value`, e se l'host non ha un contesto scrivono il
  valore comune; per gli altri nomi la radice, come oggi.
- *Le definizioni.* `defvar` e `defconst` scrivono il valore comune; la domanda
  di `defvar`, «è già visibile?», passa per la stessa lettura.
- *Le domande.* `boundp` e `symbol-value` passano per la stessa lettura;
  `all-variables` elenca anche i nomi di contesto.
- *Due primitive nuove nella base*, con i nomi di Emacs: `default-value` e
  `set-default`, che leggono e scrivono il valore comune. Senza contesti
  valgono quanto `symbol-value` e un `setq` nella radice.

#figure(
  canvas(height: 5.9cm)[
    #node(3.2cm, 0.45cm, 5.2cm, 0.6cm, [lettura di `x`], fill: paper)
    #node(3.2cm, 1.5cm, 5.2cm, 0.75cm, [gli anelli lessicali, dal più interno])
    #node(3.2cm, 2.7cm, 5.2cm, 0.75cm, [la radice: le variabili ordinarie])
    #node(3.2cm, 3.9cm, 5.2cm, 0.75cm, [`x` è una variabile di contesto?])
    #node(3.2cm, 5.15cm, 5.2cm, 0.65cm, [errore: `x` non è legata], fill: warm.lighten(85%))

    #node(11.9cm, 1.5cm, 6.4cm, 0.75cm, [il legame lessicale: un `let`, un parametro])
    #node(11.9cm, 2.7cm, 6.4cm, 0.75cm, [il valore globale, come oggi])
    #node(11.9cm, 3.9cm, 6.4cm, 0.9cm, [`context_value("x")` all'host:\ il valore della tab di contesto], fill: accent.lighten(85%))
    #node(11.9cm, 5.15cm, 6.4cm, 0.65cm, [altrimenti il valore comune, nella radice])

    #carrow((3.2cm, 0.75cm), (3.2cm, 1.12cm))
    #carrow((3.2cm, 1.88cm), (3.2cm, 2.32cm), label: [no], dx: 0.4cm)
    #carrow((3.2cm, 3.08cm), (3.2cm, 3.52cm), label: [no], dx: 0.4cm)
    #carrow((3.2cm, 4.28cm), (3.2cm, 4.82cm), label: [no], dx: 0.4cm)
    #carrow((5.8cm, 1.5cm), (8.7cm, 1.5cm), label: [c'è], dy: -0.25cm)
    #carrow((5.8cm, 2.7cm), (8.7cm, 2.7cm), label: [c'è], dy: -0.25cm)
    #carrow((5.8cm, 3.9cm), (8.7cm, 3.9cm), label: [sì], dy: -0.25cm)
    #carrow((11.9cm, 4.35cm), (11.9cm, 4.82cm), label: [`None`], dx: 0.55cm)
  ],
  caption: [
    La lettura di una variabile. A sinistra ciò che l'interprete fa oggi,
    tranne l'ultima domanda; in azzurro la sola chiamata all'host. Una
    variabile ordinaria trova il suo valore prima della domanda.
  ],
)

Il contesto si chiede a ogni lettura, sul thread che la fa. Una fiber ripresa
in un altro contesto legge i valori di quello; un thread di `spawn` legge ciò
che l'host risponde lì. È l'host a decidere, e `risp` non tiene nulla: niente
contesto corrente, niente valori per contesto. Il capitolo «Gli ambienti» del
manuale dell'interprete riceverà la sezione sulle variabili di contesto, e «Il
contratto con l'host» i due metodi.

== Nell'editor: la tab come contesto <contesto-editor>

`EditorState` implementa i due metodi con la tab di contesto: `context_value`
legge `Tab::locals` della `context_tab()` sotto il lock di lettura di `tabs`,
preso da solo, come vuole la regola «mai tenere un lock attraverso una
chiamata all'interprete»: quando l'interprete chiama l'host, l'editor non ne
tiene nessuno. `set_context_value` scrive nella stessa tabella.
`make-variable-tab-local` chiama `declare_contextual`; i valori di una tab
chiusa se ne vanno con lei.

Le impostazioni che il Rust legge (`editor/settings.rs`) le leggono oggi con
`Env::get_variable`, che non conosce il contesto e risponderebbe con il valore
comune. Passano a un lettore della facciata che chiede alla tab di contesto,
così anche una di quelle --- `display-line-numbers-type`, `echo-message-timeout`
--- si può fare della tab, e la fotografia, che le legge prima di ogni lock,
vede quelle della tab scelta.

// ===========================================================================
= Lo schermo <schermo>
// ===========================================================================

== La barra delle tab <barra>

La barra è la prima riga del frame, quando si vede. `tab-bar-show` dice quando:
t sempre, 1 --- il default, come in Emacs --- solo con più di una tab, nil mai.
Le finestre si compongono nel frame meno quella riga, come oggi si compongono
nel frame meno le righe dell'area messaggi #manuale("area-messaggi").

La compone il nucleo. `ui/tab_bar.rs` fa, dalle etichette e dalla larghezza,
una `TabBar`: per ogni tab l'etichetta, la colonna, la larghezza e se è la
scelta. `FrameSnapshot` la porta in un campo nuovo, `tab_bar: Option<TabBar>`,
e il front-end la disegna come disegna una riga di stato. L'etichetta è
`tab-bar-label-format` espansa per la tab, con gli escape della riga di stato
dove valgono: `%n` il nome, `%i` il posto da 1, `%b` il buffer della finestra
con il focus della tab; il default è `" %n "`. Quando le etichette non
stanno nella riga, la barra scorre fino a mostrare la scelta, con `<` e `>`
ai bordi. Le facce sono quelle di Emacs: `tab-bar` per la riga, `tab-bar-tab`
per la scelta, `tab-bar-tab-inactive` per le altre; un tema che non le
nomina dà quelle della riga di stato #manuale("facce").

#figure(
  canvas(height: 5.0cm)[
    #cella(0.4cm, 0.3cm, 9.6cm, 0.5cm, [], fill: paper)
    #cella(0.5cm, 0.36cm, 0.8cm, 0.38cm, [*1*], fill: accent.lighten(75%))
    #cella(1.4cm, 0.36cm, 1.4cm, 0.38cm, [rsedit], fill: paper)
    #cella(2.9cm, 0.36cm, 1.1cm, 0.38cm, [risp], fill: paper)
    #cella(0.4cm, 0.8cm, 4.8cm, 2.7cm, [`main.rs` …])
    #cella(5.2cm, 0.8cm, 4.8cm, 2.7cm, [`*eshell*` …])
    #cella(0.4cm, 3.5cm, 4.8cm, 0.4cm, [`-- main.rs   (Rust)`], fill: dim.lighten(70%))
    #cella(5.2cm, 3.5cm, 4.8cm, 0.4cm, [`-- *eshell*   (eshell)`], fill: dim.lighten(85%))
    #cella(0.4cm, 3.9cm, 9.6cm, 0.45cm, [l'area messaggi])

    #note(10.5cm, 0.38cm)[riga 0: la barra, composta dal nucleo]
    #note(10.5cm, 1.9cm)[le finestre della tab scelta,\ nel frame meno la barra]
    #note(10.5cm, 3.95cm)[l'area messaggi, del frame]
  ],
  caption: [
    Il frame con la barra: tre tab, la prima scelta. Le finestre sono quelle
    della tab scelta; barra, area messaggi e flottanti sono del frame. La barra
    dei menu, quando c'è, la disegna il front-end sopra il frame.
  ],
)

Il mouse: `handle_mouse_event` guarda la riga 0 prima delle finestre, quando la
barra si vede. Un clic sceglie la tab sotto il puntatore, il tasto centrale la
chiude, la rotella sulla barra va alla tab dopo o a quella prima. Le colonne
vengono dall'ultima barra composta, che `Tabs` ricorda come una finestra
ricorda il suo rettangolo: si clicca su ciò che si è visto. I due front-end e il
client del taglio allo schermo disegnano la riga con le facce che la fotografia
porta, come una riga di stato; la barra dei menu, che disegnano loro sopra il
frame, resta sopra quella delle tab.

== Le finestre di una tab <finestre-tab>

`Windows` tiene l'albero in vista e, per ogni tab nascosta, il suo albero con
l'id della finestra che aveva il focus. Le flottanti, il trascinamento e
l'ultimo clic sono del frame, e restano. Gli id delle finestre sono unici in
tutto l'editor: un albero nascosto tiene i suoi, e `next_id` è uno.

All'invariante del compartimento si aggiunge che ogni tab, tranne la scelta, ha
un albero da parte, e che il suo focus nomina una delle sue finestre. Le
operazioni nuove sono tre: `switch_tab(da, a)` mette da parte l'albero in vista
sotto `da` e prende quello di `a`, o ne fa uno con una finestra se `a` è nuova;
`drop_tab` butta l'albero di una tab chiusa; e il ripuntamento di `close_buffer`
riceve un successore per tab (@chiudere-buffer). `rename_buffer`, che oggi
rinomina nelle finestre in vista, rinomina in tutti gli alberi.

Le primitive delle finestre --- `select-window`, `window-buffer`,
`delete-window`, il giro di `C-x o` --- vedono solo l'albero in vista: una
finestra di una tab nascosta è come se non ci fosse, finché la sua tab non
torna. Quando una tab si nasconde, la sua finestra con il focus prende un
marcatore per il punto del suo buffer, come fa oggi una finestra che perde il
focus; tornando, `follow_focus` glielo restituisce. Il punto di ogni finestra
resta dov'era, e segue le modifiche fatte intanto dalle altre tab.

== Il cambio di tab <cambio>

`EditorState::select_tab`, sul thread dei comandi:

+ è rifiutato mentre il prompt del minibuffer è aperto (`minibuffer_is_open`),
  e un messaggio lo dice;
+ le flottanti si chiudono, restituendo il focus come fanno chiudendosi: la
  finestra a cui lo restituirebbero è nell'albero che se ne va;
+ la finestra con il focus prende come marcatore il punto del suo buffer;
+ `windows_mut`: `switch_tab(scelta, nuova)`;
+ `tabs_mut`: `select(nuova)`;
+ `follow_focus` sulla finestra con il focus dell'albero arrivato: il suo
  buffer diventa corrente e va in testa alla lista della tab;
+ `after-select-tab-hook` gira, con `previous-tab` che nomina la tab lasciata.

Nessun passo tiene due lock. Tra il quarto e il quinto `Windows` mostra
l'albero nuovo e `Tabs` nomina ancora la tab vecchia: solo il thread dei
comandi le legge insieme, ed è occupato qui.

Creare una tab: `Tabs::add` la mette dopo la scelta, poi la si sceglie come
sopra, con un albero di una finestra che mostra il buffer corrente, che così
entra nella tab nuova; `after-make-tab-hook` gira con la tab nuova come
contesto. Chiuderla: `before-close-tab-hook` gira con la tab che si chiude come
contesto, così può leggerne le variabili; se era la scelta, si sceglie la più
recente delle altre; poi `Windows::drop_tab`, `Buffers::forget_tab` e
`Tabs::remove`. L'ultima tab non si chiude.

== Sul filo <filo>

Il taglio allo schermo #manuale("remoto-schermo") porta la fotografia intera:
`screen/snapshot.rs` scrive e legge il campo nuovo --- per ogni tab
l'etichetta, la colonna, la larghezza, la scelta --- e `SCREEN_PROTOCOL` passa
da 1 a 2, così un client dell'altra versione è rifiutato al saluto, come per
ogni cambiamento della fotografia. Il clic sulla barra viaggia come ogni evento
del mouse, e lo risolve il server. Il taglio al disco non sa nulla delle tab:
un buffer di un'altra macchina sta nelle tab come ogni altro.

// ===========================================================================
= I comandi e i tasti <comandi>
// ===========================================================================

I comandi stanno in un modulo nuovo, `tabs.lisp`, sopra le primitive di
`primitives/tabs.rs`; i tasti sono quelli di Emacs, e `C-x t` oggi è libero.

#ref-table(
  columns: (2.8cm, 5.6cm, 1fr),
  header: ([Tasto], [Comando], [Che cosa fa]),
  [`C-x t 2`], [`tab-new`], [Una tab nuova dopo la scelta, con il buffer corrente, e la sceglie.],
  [`C-x t 0`], [`tab-close`], [Chiude la tab; i buffer restano. Con `C-u` chiude anche quelli che solo lei elenca, chiedendo una volta, come `C-x p k`.],
  [`C-x t 1`], [`tab-close-other`], [Chiude le altre.],
  [`C-x t o`, `C-<tab>`], [`tab-next`], [La tab dopo; con un argomento, N tab dopo.],
  [`C-x t O`, `C-S-<tab>`], [`tab-previous`], [La tab prima.],
  [`C-x t RET`], [`tab-switch`], [Una tab per nome, con il completamento, la più recente per prima; un nome nuovo fa una tab con quel nome.],
  [`C-x t r`], [`tab-rename`], [Un nome nuovo; uno già usato è rifiutato.],
  [`C-x t m`], [`tab-move`], [Sposta la tab di N posti, a sinistra se N è negativo.],
  [`C-x t b`], [`switch-to-buffer-other-tab`], [Un buffer in una tab nuova.],
  [`C-x t f`], [`find-file-other-tab`], [Un file in una tab nuova.],
  [`C-x t d`], [`dired-other-tab`], [Una directory in una tab nuova.],
  [mouse sulla barra], [---], [Il clic sceglie, il tasto centrale chiude, la rotella scorre le tab.],
  [`gt`, `gT` (Vim, Normal)], [`tab-next`, `tab-previous`], [I tasti di Vim; e i comandi Ex `:tabnew`, `:tabclose`, `:tabnext`, `:tabprevious`, con le forme brevi.],
)

`tab-remove-buffer` toglie il buffer corrente dalla tab senza chiuderlo, e non
ha un tasto. `C-<tab>` e `C-S-<tab>` arrivano dalla finestra grafica e dai
terminali che li distinguono; dove non arrivano restano `C-x t o` e `C-x t O`.
`tab-bar-show` e `tab-bar-label-format` sono impostazioni lette dal Rust: la
loro docstring sta in `SETTINGS` e il valore iniziale in `create_global_env`,
come vuole `documentazione.typ`. La pagina nuova è `tabs`.

// ===========================================================================
= I moduli <moduli>
// ===========================================================================

#ref-table(
  columns: (4.3cm, 1fr),
  header: ([Modulo], [Che cosa cambia]),
  [`buffer-list`], [`C-x b` completa sui buffer della tab, e il suo default è quello in cui si era; `C-u C-x b` su tutti. `C-x C-b` elenca la tab; `C-u C-x C-b` tutti, con una colonna che dice in quali tab sta ciascuno. Le domande «c'è ancora?» restano su `all-buffer-names`.],
  [`completion-at-point`], [`capf-buffer-words` cerca le parole nei buffer della tab, quello corrente per primo, e `capf-buffer-names` offre i loro nomi: il completamento resta dentro la tab.],
  [`menus`], [Il menu Buffers elenca la tab.],
  [`eshell`], [`M-x eshell` va alla shell dedicata della tab, `eshell`, e la fa partire se non ce n'è; `C-u M-x eshell` apre un'altra shell, che nasce nella tab. La storia resta una per tutti: è di chi scrive, non di un lavoro.],
  [`compile`, `shell`], [L'uscita di una compilazione e di `M-!` è `shell-output` della tab. La compilazione più recente e ciò che il suo lettore ha riferito diventano variabili della tab; il lavoro del lettore e il produttore delle segnalazioni portano la tab nel nome, così due compilazioni in due tab non si sostituiscono, e una non cancella le segnalazioni dell'altra.],
  [occur, ricerca nei file], [Le liste sono i dedicati `occur` e `grep` della tab; `next-error` va per tab (@risultati-tab).],
  [`project`], [Le tab di progetto (@progetto-tab).],
  [`vim`], [`gt`, `gT` e i comandi Ex delle tab.],
  [Gli altri], [Non cambiano. Aiuto, manuale, messaggi, log, temi, segnalazioni, connessioni e dired hanno buffer di tutto l'editor, che entrano nelle tab dove li si guarda; `lsp` ha un server per radice e le segnalazioni per file; il salvataggio automatico, la sorveglianza dei file e la colorazione lavorano su tutti i buffer.],
)

== Il progetto in una tab <progetto-tab>

Il modulo dei progetti è il primo cliente delle tab. Lo fa con un
interruttore, `project-tab-mode`, spento all'avvio come `project-claim-mode`.
Acceso:

- `C-x p p` sceglie la tab del progetto e, se non c'è, la crea: con il nome del
  progetto (`project-name`), la radice come directory, e la radice in
  `project-tab-root`, una variabile della tab. Poi esegue lì il comando scelto,
  come oggi dentro `project-with-root`.
- `project-root` senza argomento, dopo la radice forzata, quella rivendicata dal
  buffer e quella della sua directory, risponde con `project-tab-root`. Un
  buffer fuori da ogni progetto guardato in una tab di progetto --- `*scratch*`,
  `*Help*` --- lavora per il progetto della tab, e `C-x p f` lì cerca i suoi
  file. È un cambiamento della decisione «Nessun progetto corrente» del
  manuale #manuale("mod-project"): non c'è ancora uno stato da tenere allineato
  con il buffer, ma una tab può portare un progetto, che risponde per ultimo.
- La shell del progetto, `*NOME-eshell*`, è anche la shell dedicata della tab:
  `M-x eshell` e `C-x p e` portano alla stessa.
- `C-u C-x t 0` su una tab di progetto chiude con la tab i buffer che solo lei
  elenca, con le domande di `C-x p k`.

I buffer del progetto restano trovati, non registrati: `project-buffers` e
`C-x p b` non cambiano, e un file del progetto aperto in un'altra tab resta lì.
`C-x b`, che segue la tab, e `C-x p b`, che segue il progetto, rispondono a
due domande diverse.

// ===========================================================================
= Ciò che il Lisp vede <superficie>
// ===========================================================================

Dove una funzione prende TAB, TAB è il numero di una tab o il suo nome, e nil,
o assente, è la tab di contesto. Le funzioni e i comandi nuovi avranno la loro
pagina, `tabs`; cambiano le pagine `buffers`, `completion`, `eshell`,
`compile`, `project`, `windows` e `vim`.

#ref-table(
  columns: (6.4cm, 1fr),
  header: ([Nome], [Che cosa]),
  [`(current-tab)`, `(selected-tab)`], [il numero della tab di contesto, e di quella scelta],
  [`(tab-list)`], [i numeri delle tab, nell'ordine della barra],
  [`(tab-name &optional TAB)`], [il nome],
  [`(tab-new &optional NAME)`], [comando e funzione: una tab nuova, scelta; il suo numero],
  [`(tab-select TAB)`], [sceglie TAB; nil se il cambio è rifiutato],
  [`(tab-close &optional TAB KILL)`], [comando: chiude la tab; con KILL anche i buffer che solo lei elenca],
  [`tab-close-other`, `tab-next`, `tab-previous`, `tab-switch`, `tab-rename`, `tab-move`], [comandi (@comandi)],
  [`(with-tab TAB FUNCTION)`], [chiama FUNCTION con TAB come tab di contesto, senza mostrarla],
  [`(tab-buffer-names &optional TAB)`], [i buffer della tab, dal più recente],
  [`(tab-add-buffer BUFFER &optional TAB)`, `(tab-remove-buffer &optional BUFFER TAB)`], [aggiunge alla lista, toglie dalla lista; il secondo è anche un comando],
  [`(buffer-tabs &optional BUFFER)`], [le tab che elencano BUFFER],
  [`(tab-buffer KEY &optional TAB)`], [il buffer dedicato a KEY, o nil],
  [`(tab-buffer-create KEY NAME &rest ARGS)`], [il buffer dedicato a KEY della tab di contesto, creato con `buffer-create` e ARGS se manca],
  [`(set-tab-buffer KEY BUFFER &optional TAB)`], [dedica un buffer che c'è già; con BUFFER nil libera la chiave],
  [`(tab-directory &optional TAB)`, `(set-tab-directory DIRECTORY &optional TAB)`], [la directory della tab, nil se non ne ha],
  [`(make-variable-tab-local SYMBOL)`], [fa SYMBOL della tab],
  [`(tab-local-value SYMBOL &optional TAB)`, `(set-tab-local-value SYMBOL VALUE &optional TAB)`], [il valore di una tab],
  [`(kill-tab-local-variable SYMBOL &optional TAB)`, `(tab-local-variable-p SYMBOL &optional TAB)`], [toglie il valore della tab; dice se ne ha uno],
  [`(default-value SYMBOL)`, `(set-default SYMBOL VALUE)`], [il valore comune; primitive di `risp`],
  [`switch-to-buffer-other-tab`, `find-file-other-tab`, `dired-other-tab`], [comandi],
  [`tab-bar-show`], [quando si vede la barra: t, 1 o nil],
  [`tab-bar-label-format`], [l'etichetta di una tab, con `%n`, `%i`, `%b`],
  [`after-make-tab-hook`, `after-select-tab-hook`, `before-close-tab-hook`], [gli hook; `previous-tab` nomina la tab lasciata],
  [`tab-bar`, `tab-bar-tab`, `tab-bar-tab-inactive`], [le facce della barra],
  [`project-tab-mode`, `project-tab-root`], [del modulo dei progetti (@progetto-tab)],
)

// ===========================================================================
= Le fasi <fasi>
// ===========================================================================

Ogni fase si chiude con i test verdi e lascia un editor che funziona; le prime
due non cambiano nulla di ciò che l'utente vede con una tab sola. Ognuna porta
la sua parte della pagina `tabs` e del capitolo del manuale, `<le-tab>`, come
vuole la lista di controllo di `documentazione.typ`. Questo progetto resta
intero fino all'ultima fase, perché le fasi lo leggono: alla fine ciò che vale
ancora è nel manuale, e il progetto si toglie.

// Una riga, una fase: non si spezza tra due pagine.
#set table.cell(breakable: false)
#ref-table(
  columns: (0.7cm, 5.4cm, 4.8cm, 1fr),
  header: ([], [Che cosa], [Come si prova], [Alla fine]),
  [0], [`TabId`, `Tabs` con una tab; la tab di contesto, `with-tab`, la cattura nei quattro posti; la directory della tab; i risultati della tab al posto di `current_results`], [i test di oggi, che non cambiano; una callback dovuta e un lavoro Lisp girano per la tab in cui sono nati; `next-error` dopo `with-tab`], [lo stesso editor, con una tab],
  [1], [le liste dei buffer e i dedicati in `Buffers`; gli alberi delle tab in `Windows`; creare, scegliere, chiudere; `close_buffer` su tutti gli alberi; le primitive delle tab e i tre hook], [due tab da Lisp: un buffer nato in una non è nell'altra; chiuso, esce da tutte e due e le finestre nascoste lo lasciano; il punto di una finestra nascosta segue le modifiche; il cambio rifiutato con un prompt aperto], [le tab da `M-:`, senza barra],
  [2], [la barra: `ui/tab_bar.rs`, il campo della fotografia, le facce, la TUI e la finestra, il mouse; `SCREEN_PROTOCOL` 2], [la fotografia con due tab ha la riga e le finestre sotto; un clic sceglie; i test della TUI e di `gui/tests.rs`; la barra sul filo, andata e ritorno], [vedere le tab e cliccarle],
  [3], [`tabs.lisp`: i comandi, `C-x t`, `C-<tab>`; `tab-bar-show`, `tab-bar-label-format`; la pagina `tabs`; `buffer-list`, `completion-at-point` e `menus` sulla tab], [`guide_tests` per i tasti e la pagina; `C-x b` offre la tab e `C-u C-x b` tutti; le parole completate vengono dalla tab], [usare le tab],
  [4], [`risp`: le variabili di contesto, i due metodi, `default-value`, `set-default`; i capitoli del manuale dell'interprete], [i test dell'interprete con un host a due contesti: lessicale contro contesto, `setq`, `set-default`, `defvar`, `boundp`, una fiber ripresa nell'altro contesto; la suite delle prestazioni, prima e dopo, sulle variabili globali], [un interprete che sa chiedere il contesto],
  [5], [le variabili della tab: le primitive, i due metodi di `EditorState`; le impostazioni del Rust lette attraverso il contesto], [una variabile ha due valori in due tab; `setq` in una callback di sfondo scrive nella tab del lavoro; una tab chiusa porta via i suoi valori], [moduli con uno stato per tab],
  [6], [i buffer dedicati, `tab-buffer-create`; eshell, compile, shell, occur e la ricerca nei file per tab; `vim`], [`eshell_tests` con due tab: due shell; due compilazioni in due tab tengono le loro uscite, i loro risultati e le loro segnalazioni], [una shell e una compilazione per tab],
  [7], [`project-tab-mode`: `C-x p p` nella tab del progetto, `project-tab-root`, la shell del progetto come shell della tab], [i test di `project` con due progetti in due tab], [un progetto per tab],
)

La fase 4 è dell'altro repository e non chiede nulla all'editor: può andare
insieme alle fasi da 1 a 3. Le altre vanno in ordine: la 5 chiede la 0 e la 4,
la 6 la 1 e la 5, la 7 la 6.

Dopo, e solo se servirà: le tab salvate nella sessione e riaperte all'avvio;
`tab-undo`, che riapre l'ultima tab chiusa; una lista delle tab in un buffer
(@domande).

// ===========================================================================
= Le decisioni <decisioni>
// ===========================================================================

+ *Nel nucleo, non in un modulo Lisp.* Il `tab-bar.el` di Emacs è Lisp sopra
  le configurazioni delle finestre, e i pacchetti che separano i buffer
  (perspective, tabspaces) sono Lisp sopra di lui, con un hook per ogni
  momento in cui un buffer nasce o si mostra. Qui quei momenti sono pochi
  punti della facciata, i lavori di sfondo catturano già un contesto in Rust,
  e la barra è una riga della fotografia: dal nucleo la regola vale per tutti
  senza un hook. Il Lisp tiene ciò che è politica: i comandi, i tasti, il
  progetto in una tab. Scartato: un modulo come `tab-bar.el`, che non vedrebbe
  le callback di sfondo né i buffer creati dal Rust.
+ *Un'area di lavoro, non una configurazione di finestre.* Una tab che tiene
  solo le finestre è ciò che dà Emacs da solo: `C-x b` offrirebbe ogni buffer e
  la shell sarebbe una. Ciò che serve è separare gli elenchi, i buffer di
  servizio e il completamento, e la disposizione delle finestre è un pezzo di
  questo.
+ *Una tabella dei buffer sola.* Un buffer ha un nome unico in tutto l'editor,
  e una tab lo elenca. Scartato: i nomi per tab, con un `*eshell*` in ogni tab
  con lo stesso nome. Ogni parte del nucleo che nomina un buffer --- finestre,
  scrittori, processi, risultati, segnalazioni, lavori, callback --- dovrebbe
  sapere di quale tab parla, e un nome scritto in un messaggio o in un
  `M-:` non direbbe più quale buffer è.
+ *L'appartenenza registrata, non trovata.* Per i buffer del progetto il
  modulo ha deciso il contrario: trovati dalla directory, giusti per
  costruzione. L'elenco di una tab non è una proprietà del file ma di dove si
  è lavorato --- lo stesso file guardato in due tab, un aiuto aperto qui ---,
  e non lo si può dedurre. Tenerlo costa poco perché nasce e cambia solo nel
  nucleo, nelle stesse operazioni che tengono `current` e i recenti.
+ *Si entra guardando.* Un buffer entra nella tab in cui lo si mostra, anche
  se è nato altrove: l'elenco è ciò che si è usato lì. Scartato: entrare solo
  nascendo, che lascerebbe fuori da `C-x b` l'aiuto aperto un'ora fa e
  guardato in tutte le tab.
+ *Più tab per un buffer.* Lo stesso file aperto in due tab è lo stesso
  buffer, con un testo e un undo. Scartato: una copia per tab, cioè due testi
  dello stesso file che si sovrascrivono a vicenda.
+ *I prompt e i completamenti in nessuna tab.* Sono del frame e durano una
  domanda: in un elenco di buffer non servono a nessuno.
+ *Chiudere una tab non chiude i buffer.* Un buffer può avere modifiche, un
  processo, una copia di recupero: si chiude quando lo si chiede, con
  `C-u C-x t 0` che chiede una volta. Gli orfani restano raggiungibili da
  `C-u C-x b`. Scartato: chiudere i buffer che solo lei elencava, come
  `persp-kill`, che perderebbe una shell al primo `C-x t 0`.
+ *`all-buffer-names` resta di tutti.* I moduli lo usano in una trentina di
  posti come «c'è ancora questo buffer?», e quella domanda non dipende dalla
  tab: farlo seguire la tab romperebbe in silenzio ognuno di quei posti. Gli
  elenchi per le persone passano a `tab-buffer-names`.
+ *La tab di contesto come la directory di ambito.* Un `thread_local` con una
  guardia, catturato dove nasce un lavoro e rimesso dove gira, è già il modo
  dell'editor di dire «questo lavoro è di lì», e ha già i suoi quattro posti.
  Scartati: la sola tab scelta per tutti, che metterebbe nella tab che si
  guarda l'uscita di una compilazione partita in un'altra; e la tab come
  argomento di ogni primitiva, che cambierebbe ogni modulo.
+ *Le variabili della tab nella ricerca, non scambiate al cambio.* Il modo più
  semplice di dare una variabile a ogni tab è scambiarne i valori nella radice
  quando si cambia tab, come le variabili di perspective: nessun costo in
  lettura, e niente nell'interprete. Ma un lavoro Lisp gira sull'esecutore
  mentre il thread dei comandi cambia tab, e vedrebbe a metà di un passo i
  valori di un'altra tab, o scriverebbe i suoi in quella; e `with-tab`
  dovrebbe scambiare per tutti i thread. Con la domanda all'host ogni thread
  legge i valori della sua tab di contesto. Scartato anche: solo dati della
  tab letti con una funzione, come `buffer-get`, che chiederebbe di riscrivere
  ogni lettura dello stato dei moduli.
+ *`risp` non sa che cosa sia una tab.* L'interprete sa che il valore di certe
  variabili dipende da un contesto, e lo chiede; che cosa sia un contesto lo
  decide l'host, come già decide il carburante e la pila delle chiamate. Le
  variabili del buffer, se un giorno serviranno, useranno lo stesso passo
  (@domande).
+ *La tabella di contesto nella radice, non un segno su ogni legame.* Con i
  valori comuni in una tabella loro, una variabile ordinaria si trova dove si
  trova oggi, e solo una ricerca mancata fa la domanda. Scartati: un insieme
  dei nomi di contesto letto a ogni ricerca arrivata alla radice, che costa un
  lock e un hash a ogni lettura di una globale; e un segno in ogni legame, che
  cambia il tipo delle tabelle di ogni ambiente per un fatto che vale solo
  nella radice.
+ *`setq` scrive nella tab.* Come una variabile di
  `make-variable-buffer-local` in Emacs: un modulo che dichiara una variabile
  della tab vuole che ogni scrittura resti lì. Il valore comune si scrive con
  `set-default`. Scartato: le due forme di Emacs, `make-local-variable` per un
  solo buffer e quella automatica, che qui raddoppierebbero le regole senza un
  caso che le chieda.
+ *La directory della tab dopo quella del buffer.* Un buffer di file legge i
  nomi accanto al suo file anche in una tab di progetto, come decide il
  manuale; la tab dà la sua directory solo a chi non ne ha una. Scartato: la
  tab prima del buffer, che farebbe leggere un `C-x C-f` relativo dalla radice
  e non da dove si legge il file.
+ *I risultati di `next-error` per tab.* `M-g n` si preme nel file da
  correggere, ed è la tab che dice di quale lavoro: una ricerca fatta in
  un'altra tab non deve prendersi il `M-g n` di questa.
+ *Gli alberi delle tab in `Windows`.* Rinominare e chiudere un buffer
  ripuntano già le finestre sotto quel lock; con gli alberi nascosti accanto lo
  fanno in un passo solo, e gli id restano di un contatore solo. Scartato:
  gli alberi in `Tabs`, che chiederebbe alla facciata di aggiornarli a parte, e
  lascerebbe un momento in cui una finestra nascosta nomina un buffer chiuso.
+ *Le flottanti si chiudono al cambio.* Ognuna ricorda la finestra a cui
  restituire il focus, che è nell'albero che se ne va. Durano un momento --- un
  aiuto al punto, un backtrace --- e riaprirle costa poco.
+ *Con un prompt aperto la tab non cambia.* La risposta a un prompt gira dove
  la domanda è stata fatta: un nome relativo di `C-x C-f` si legge dalla
  directory del buffer di prima. Cambiare tab in mezzo applicherebbe la
  risposta in un'altra area di lavoro, e il prompt, una finestra affiancata in
  basso, andrebbe portato da un albero all'altro.
+ *La barra la compone il nucleo.* Diversamente dalla barra dei menu, che ha
  menu veri nella finestra grafica, una barra di tab è una riga di testo con
  delle facce: composta nel nucleo è la stessa nella TUI, nella finestra e nel
  client remoto, e il clic si risolve dove si sa che cosa c'è sotto. Scartato:
  le etichette al front-end, che dovrebbe rifare la disposizione e mandare
  indietro «tab 3» con un metodo nuovo nella superficie pubblica.
+ *La barra solo con più di una tab, per difetto.* È il default di Emacs, e
  con una tab sola la riga non direbbe nulla: l'editor resta quello di oggi.
+ *I buffer dedicati per chiave.* Un modulo trova la sua shell con
  `tab-buffer`, non con un nome: il nome resta libero di essere quello di oggi
  con una tab sola, e di cambiare. Scartati: un nome fisso per tab, come
  `*rsedit-eshell*` per ogni tab, che non sopravvive a un `rename-buffer`; e
  una variabile della tab con il nome del buffer, che una rinomina lascerebbe
  indietro.
+ *Il nome dato, poi quello con la tab.* Con una tab sola i nomi sono quelli di
  oggi; con più tab, `*eshell*<rsedit>` dice di quale tab è, nella forma con
  le parentesi angolari che i nomi uguali già usano.
+ *Ogni tab ha un nome.* Serve a sceglierla con `C-x t RET` e a nominare i suoi
  buffer dedicati. Scartato: il nome del buffer corrente come in Emacs, che
  cambia a ogni `C-x b` e non può dire di quale tab è una shell; chi lo
  preferisce nella barra scrive `%b` in `tab-bar-label-format`.
+ *Gli id non tornano.* Come quelli delle finestre: un numero tenuto da un
  lavoro di sfondo non può finire a nominare una tab nata dopo.
+ *I tasti di Emacs.* `C-x t` è libero, e chi viene da Emacs li conosce; in
  Vim, quelli di Vim.
+ *Il progetto della tab risponde per ultimo.* `project-root` guarda prima il
  buffer, come oggi: un file di un altro progetto aperto qui è di quel
  progetto. La tab dà il suo solo a chi non ne ha uno.
+ *Le tab non si salvano, per ora.* L'editor non riapre i buffer a un nuovo
  avvio, e riaprire le tab vorrebbe dire riaprire i loro file e ricominciare le
  loro shell: è una funzione a sé (@domande).

// ===========================================================================
= Domande aperte <domande>
// ===========================================================================

- *Salvare le tab.* I nomi, le directory, le radici dei progetti e i file di
  ogni tab starebbero bene tra i valori tenuti nella sessione; resta da
  decidere se riaprire anche i file, che è un `desktop` di Emacs, e che cosa
  fare delle shell.
- *Le variabili del buffer.* Le variabili di contesto permetterebbero le
  variabili locali del buffer, che l'editor oggi non ha e sostituisce con i
  dati del buffer. L'ordine sarebbe quello di Emacs: il buffer, poi la tab,
  poi il valore comune. Va visto se `fill-column` e simili lo vogliono.
- *Che cos'altro per tab.* L'anello delle uccisioni, la storia dei prompt e i
  file recenti restano di tutti, come in Emacs. `C-x p r` filtra già i recenti
  per progetto; la lista delle segnalazioni potrebbe filtrare per i buffer
  della tab.
- *I nomi del produttore e del lavoro di `compile`.* Due compilazioni in due
  tab non devono cancellarsi le segnalazioni: un produttore per tab
  (`compile` più il numero della tab) le separa, ma cambia il nome che la
  lista delle segnalazioni mostra. Da decidere nella fase 6.
- *Il costo della domanda all'host.* Va misurato con la suite di
  `PERFORMANCE.md` su un modulo che legge spesso una variabile della tab; se
  pesa, la tab di contesto può stare in una copia senza lock, aggiornata al
  cambio.
- *Due client sulla stessa sessione* del taglio allo schermo vedono la stessa
  tab scelta. Una tab scelta per client chiederebbe due alberi in vista, cioè
  due frame: da vedere se serve, insieme alla regola della dimensione.
- *Gli orfani.* Sono raggiungibili, ma nessuna lista li mostra se non quella di
  tutti: forse la tab scelta dovrebbe adottare un orfano che un processo fa
  scrivere, come una shell la cui tab si è chiusa.
- *Rinominare una tab* lascia ai suoi dedicati il nome di prima,
  `*eshell*<vecchio>`: da vedere nell'uso se convenga rinominarli insieme.
