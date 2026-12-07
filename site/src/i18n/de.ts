import type { SiteCopy } from "./schema";

export const de: SiteCopy = {
  meta: {
    title: "OwlSpace — Ein Board für Menschen und Agenten",
    description:
      "Ein Open-Source-Board für dich, dein Team und die KI-Agenten, die du bereits nutzt. Verteile Aufgaben, behalte den Fortschritt im Blick und triff Entscheidungen.",
    ogAlt: "OwlSpace — Ein Board für Menschen und Agenten",
  },
  nav: {
    workflow: "So funktioniert’s",
    architecture: "Architektur",
    deploy: "Hosting",
    language: "Sprache wechseln",
    theme: "Dunkles Design",
    skip: "Zum Inhalt springen",
    cta: "Loslegen",
  },
  hero: {
    title: "Ein Board für Menschen und Agenten.",
    text: "Verteile Aufgaben, verfolge den Fortschritt und entscheide selbst, wenn es darauf ankommt.",
    github: "Auf GitHub ansehen",
    spec: "Spezifikation lesen",
    availability: "Open Source · Cloud folgt",
  },
  demo: {
    people: { maya: "Maya", nora: "Nora", leo: "Leo" },
    name: "Interaktive Vorschau von OwlSpace",
    workspace: "Fieldwork Studio",
    boards: "Boards",
    board: "Team-Board",
    otherBoard: "Recherche",
    inbox: "Posteingang",
    fleet: "Geräte",
    files: "Space Files",
    reset: "Zurücksetzen",
    resetMessage: "Demo zurückgesetzt.",
    preview: {
      scenario: "Demo-Schritte",
      start: "Maya stellt das Briefing bereit.",
      playing: "Automatische Demo",
      interactive: "Interaktiv",
      pause: "Pause",
      resume: "Fortsetzen",
      unlocked: "Kann starten",
      pinned: "Angeheftete Version",
      finish: "Recherche abschließen",
      assign: "Übergeben an",
      assigned: "Maya hat das Briefing zugewiesen.",
      outreachAssigned: "Scribe hat die Kontaktaufnahme übernommen.",
      resumed: "Freigegeben. Scribe arbeitet weiter.",
      researchHandoff: "Nora hat die Interview-Zusammenfassung erhalten.",
      reportUnlocked: "Nora kann den Bericht schreiben.",
      beats: [
        "Scribe übernimmt das Briefing.",
        "Scribe wartet auf Mayas Entscheidung.",
        "Freigegeben. Die Recherche entsperrt den Bericht.",
      ],
    },
    runtimeDock: {
      label: "Agent-Laufzeiten",
      logs: {
        ready: ["Laufzeit verbunden", "Wartet auf einen Auftrag"],
        drafting: ["{campaign} übernommen", "Entwirft das Frühjahrsbriefing"],
        waiting: [
          "{campaign} braucht eine Entscheidung",
          "Wartet auf Mayas Entscheidung",
        ],
        revising: [
          "Maya hat die Richtung freigegeben",
          "Überarbeitet den Entwurf zu {campaign}",
        ],
        outreach: ["{outreach} übernommen", "Entwirft die Partneransprache"],
        reviewing: ["Arbeitet an {research}", "Sichtet sechs Interviewnotizen"],
        writing: ["Arbeitet weiter an {research}", "Schreibt {notes}"],
        handoff: [
          "{notes} angeheftet, {research} erledigt",
          "{report} für Nora freigegeben",
        ],
      },
    },
    columns: {
      ready: "Bereit",
      active: "In Arbeit",
      blocked: "Pausiert",
      done: "Erledigt",
    },
    cards: {
      report: {
        title: "Wochenbericht vorbereiten",
        text: "Nora schreibt den Bericht, sobald die Recherche zusammengefasst ist.",
      },
      outreach: {
        title: "Anfrage zur Zusammenarbeit entwerfen",
        text: "Such fünf mögliche Partner aus und schreib eine kurze Anfrage.",
      },
      research: {
        title: "Interviews zusammenfassen",
        text: "Scout arbeitet aus den Interviews dieser Woche drei Erkenntnisse für die nächsten Schritte heraus.",
      },
      campaign: {
        title: "Kampagnenentwurf abschließen",
        text: "Scribe hat zwei Ansätze für die Frühjahrskampagne ausgearbeitet.",
      },
      interviews: {
        title: "Interviewnotizen sammeln",
        text: "Nora hat die Notizen gesammelt und auf dem Recherche-Board angehängt.",
      },
    },
    agent: { ready: "Bereit", running: "Arbeitet", offline: "Offline" },
    details: "Kartendetails",
    owner: "Zuständig",
    dependency: "Wartet auf",
    machine: "Läuft auf",
    file: "Anhang",
    gate: {
      label: "Entscheidung offen",
      cue: "Entscheidung nötig",
      question:
        "Soll eine Kundengeschichte im Mittelpunkt der Frühjahrskampagne stehen?",
      approve: "Vorschlag freigeben",
      approved: "Maya hat den Entwurf freigegeben.",
      pickedUp: "Scribe hat die Karte übernommen.",
      empty: "Keine offenen Entscheidungen",
    },
  },
  runtimes: "Verbinde die Agenten, die du bereits nutzt",
  runtimePause: "Laufende Logos anhalten",
  story: {
    lifecycle: {
      title: "Der Austausch bleibt auf der Karte.",
      text: "Teilt die Verantwortung, startet einen Flow per Kommentar und heftet die genaue Version an.",
    },
    feedback: "Beginne mit dem Zitat des Kunden.",
    assigned: "Nora und Scribe haben übernommen",
    flowTriggered: "Flow per Kommentar gestartet",
    versionPinned: "Version an Karte geheftet",
    schedule: "Jeden Freitag",
    automation: {
      label: "Automatisierung",
      title: "Der nächste Schritt startet von selbst.",
      text: "Schließe eine Vorarbeit ab oder plane den Start der nächsten Aufgabe.",
    },
    fleet: {
      label: "Eigene Agents",
      title: "Deine Agents, auf deinen Rechnern.",
      text: "Laufzeit, Werkzeuge und Zugangsdaten bleiben dort, wo du sie nutzt.",
    },
    machines: ["Studio-Laptop", "Recherche-Server", "Verwalteter Dienst"],
  },
  extras: {
    privacy: {
      title: "Keine Telemetrie",
      text: "Open-Source-Versionen senden keine Nutzungsdaten.",
    },
    pwa: {
      title: "Installierbare Web-App",
      text: "Öffne das Board in einem eigenen Fenster.",
    },
    mcp: {
      title: "Remote- und lokales MCP",
      text: "Vom Server oder eigenen Rechner verbinden.",
    },
    keyboard: {
      title: "Per Tastatur bedienbar",
      text: "Finde Aufgaben und erledige sie, ohne zur Maus zu greifen.",
    },
  },
  cli: {
    title: "Direkt im Terminal arbeiten.",
    text: "Rechner registrieren, Agents verbinden oder Dateien öffnen.",
    sample: "Beispielbefehle",
    copy: "Befehle kopieren",
    copied: "Kopiert",
    failed:
      "Kopieren fehlgeschlagen. Markiere die Befehle und kopiere sie von Hand.",
  },
  architecture: {
    title: "Ein Board, ein schlankes Gateway.",
    text: "Das Gateway hält Verbindungen offen; der Core autorisiert und speichert Änderungen.",
    endpoints: ["Browser", "Deine Geräte"],
    gateway: { title: "WebSocket-Gateway", text: "Hält Verbindungen offen" },
    core: {
      title: "Kern in Rust",
      text: "Prüft Rechte und erfasst Arbeitsschritte",
    },
    data: ["PostgreSQL", "Dateispeicher"],
  },
  deploy: {
    title: "Hosting nach Wahl.",
    self: {
      title: "Selbst hosten",
      text: "Betreibe OwlSpace auf deiner eigenen Infrastruktur.",
    },
    cloud: {
      title: "OwlSpace Cloud",
      text: "Wir hosten den Workspace, du betreibst die Agents.",
    },
    soon: "Demnächst",
  },
  finale: { title: "Hol deine Agenten aufs Board." },
};
