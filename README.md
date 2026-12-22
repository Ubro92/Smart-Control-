# Tabula

Un solo pannello, leggero e portable, per **ventole e luci RGB** del PC: hub NZXT Smart Device V2,
scheda madre ASUS (ventole, LED Aura, striscia ARGB) e RAM DDR5 con controller ENE. Un eseguibile
di pochi MB, senza servizi, senza installer e senza il software OEM che pesa e va in conflitto.

Pagine per dispositivo (Hub NZXT, Scheda madre, Memoria RAM), un profilo ventole globale
(Silenzioso, Bilanciato, Prestazioni o personale), curve per ogni ventola con il sensore che scegli
tu, colori per singola ventola o per singolo LED, effetti animati e aggiornamento dal repository
con un clic. Altri dispositivi (per esempio il mouse) arriveranno come nuove pagine.

## Cosa fa di diverso dal software OEM

* Scegli **tu** da quale sensore dipende ogni ventola (`cpu.tctl`, `gpu.0.temp`, o una combinazione).
* Il segnale viene **filtrato**: media mobile sulla temperatura + salita rapida / discesa lenta
  del duty. I picchi di boost del Ryzen non portano più le ventole a 100%.
* Le ventole della scheda madre sono **opt-in** per intestazione: spenta = resta il BIOS al
  comando, e il controllo viene restituito al BIOS quando il programma si chiude.
* Se non c'è nessuna temperatura valida le ventole vanno al duty di sicurezza (`failsafe_duty`).
* Riconnessione automatica e re-inizializzazione dopo sospensione/ibernazione; i colori vengono
  rimandati poco dopo l'avvio, nel caso il controller non fosse ancora pronto.
* Si aggiorna da solo: Impostazioni › Aggiornamenti (o `tabula update`) scarica l'ultima release,
  verifica l'SHA-256, sostituisce l'exe e riavvia.

## Primo avvio (Windows, 5 passi)

1. **Chiudi NZXT CAM** e disattiva il suo avvio automatico (meglio disinstallarlo, compreso il
   servizio "CAM Service"): due programmi non devono pilotare lo stesso controller.
2. Installa il driver **PawnIO** (https://pawnio.eu). Serve solo per leggere la temperatura
   del Ryzen, e `tabula.exe` deve girare **come amministratore**: al doppio clic Windows chiede la conferma (UAC)
   e il programma si riavvia da solo con i permessi giusti.
3. Il modulo firmato per il Ryzen (`AMDFamily17.bin`) è **già incorporato** nell'exe: non devi
   scaricare altro.
4. Per i test apri PowerShell **come amministratore** nella cartella e prova, un comando alla volta:

   ```
   .\tabula.exe sensors          # deve mostrare cpu.tctl e gpu.0.temp
   .\tabula.exe status           # firmware, RPM e duty delle 3 ventole
   .\tabula.exe fan 1 30         # Front al 30%
   .\tabula.exe color 1 fixed FF5000
   .\tabula.exe run -v           # loop completo con log di ogni ciclo (Ctrl+C per uscire)
   ```
5. Opzionale, solo se lo vuoi: `.\tabula.exe autostart on` (una volta, da amministratore) lo fa
   partire a ogni accesso; `autostart off` lo toglie. Non installa nulla: crea solo
   un'attività pianificata che punta all'exe. Se sposti la cartella, rifallo.

**Portable:** tutto vive nella cartella dell'exe. `settings.json` (creato con i valori di default
al primo avvio se manca), `tabula.log`. (Facoltativo: un `AMDFamily17.bin` più recente accanto all'exe sostituisce quello incorporato.) Nessuna scrittura altrove, nessun
installer. L'unica cosa non portable è il driver PawnIO, che è di sistema.

Il file `settings.json` incluso contiene già le tue curve e i colori **importati dal profilo
attivo di CAM** (Silent; Front/Top/Retro; arancio `FF5000`, striscia al 3%).
Per reimportarli: `tabula import-cam "%APPDATA%\NZXT CAM\DataStorage\latest\user"`.

## settings.json

```jsonc
{
  "poll_ms": 1000,          // periodo del ciclo
  "failsafe_duty": 60,      // duty se manca la temperatura / all'uscita
  "keepalive_s": 10,        // rinvia il duty almeno ogni N secondi
  "fans": [{
    "name": "Front", "channel": 1,
    "source": "cpu.tctl",   // vedi sotto
    "curve": [[20,0],[55,0],[60,19],[80,86],[85,100]],   // [°C, duty %]
    "filter": { "smooth_s": 8, "rise_pct_s": 10, "fall_pct_s": 1.5, "min_step": 2 },
    "min_duty": 0, "max_duty": 100
  }],
  "lighting": [
    { "channel": 1, "mode": "fixed", "colors": ["FF5000"], "brightness": 1.0 },
    { "channel": 2, "mode": "fixed", "colors": ["FF5000"], "brightness": 0.03 }
  ]
}
```

**Sorgenti** (`source`):

| forma | significato |
|---|---|
| `"cpu.tctl"` | un sensore (Ryzen Tctl/Tdie; su Zen 4 sono lo stesso valore) |
| `"cpu.ccd1"`, `"cpu.ccds.max"` | temperatura del singolo CCD / massimo tra i CCD (Zen 2-5) |
| `"gpu.0.temp"` | GPU NVIDIA (NVML) |
| `{"max": ["cpu.tctl", {"sensor":"gpu.0.temp","scale":0.8}]}` | il più caldo tra i due, con la GPU pesata all'80% |
| `{"avg": [...]}` / `{"weighted": [[0.7,"cpu.tctl"],[0.3,"gpu.0.temp"]]}` | media / media pesata |
| `{"sensor":"gpu.0.temp","scale":1.0,"offset":-5}` | sensore con scala e offset |

I sensori non disponibili vengono ignorati; se non ne resta nessuno scatta il failsafe.
`tabula sensors` elenca gli id realmente disponibili sul tuo PC.

**Filtro** (per ventola): `smooth_s` = costante di tempo della media (0 = nessun filtro),
`rise_pct_s` / `fall_pct_s` = massima variazione del duty al secondo in salita / discesa,
`min_step` = non invia variazioni inferiori a N punti percentuali. Per ventole più reattive
alza `rise_pct_s` e abbassa `smooth_s`; per ventole più silenziose fai il contrario.

**Illuminazione**: `tabula modes` elenca le modalità (fixed, breathing, spectrum-wave, ...).
La luminosità è applicata scalando i colori via software, come fa CAM, quindi nelle modalità
senza colori (spectrum-wave, rainbow-*) non ha effetto.

## Cose da sapere

* Doppio clic su `tabula.exe` = `tabula run` (tray icon, nessuna finestra console). Si ferma con
  tasto destro sull'icona → Esci (le ventole dell'hub restano all'ultima velocità, le intestazioni
  della scheda madre tornano al BIOS).
* Se all'avvio qualcosa non va compare una finestra di errore, che finisce anche in `tabula.log`.
* I comandi da terminale (`tabula sensors`, `status`, ...) funzionano ancora: lanciali da un prompt dei comandi.
* I percorsi Windows (accesso HID al controller e PawnIO) sono compilati ed eseguiti solo su
  Windows: sono stati scritti seguendo liquidctl e le API ufficiali di PawnIO, ma la prima prova
  reale è sul tuo PC. Se qualcosa non va mandami l'output dei comandi sopra e `tabula.log`.
* Se il programma viene terminato a forza (Gestione attività) le ventole restano all'ultimo duty
  impostato, e le intestazioni della scheda madre in modalità manuale fino al riavvio del PC o
  del programma.
* Per i LED della scheda madre e delle RAM chiudi Armoury Crate / Aura Sync: si contendono i LED.

## Compilare

```
cargo test
cargo build --release     # target/release/tabula.exe su Windows
```
Il workflow `.github/workflows/build.yml` compila e impacchetta tutto su GitHub Actions
(artifact "Tabula").

Licenza: GPL-3.0-or-later (vedi `THIRD_PARTY.md`).
