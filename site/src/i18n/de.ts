import type { SiteCopy } from "./schema";

export const de: SiteCopy = {
  meta: {
    title: "OwlSpace — Ein Board für Menschen und Agenten",
    description:
      "Ein gemeinsamer Arbeitsbereich für dein Team, @Space und eure KI-Agenten. Kontext, Entscheidungen und Übergaben bleiben bei der Aufgabe. OwlSpace Cloud kommt bald.",
    ogAlt: "OwlSpace — Ein Board für Menschen und Agenten",
  },
  nav: {
    workflow: "So funktioniert’s",
    capabilities: "Kontext und Ansichten",
    deploy: "Cloud und Self-Hosting",
    faq: "FAQ",
    language: "Sprache wechseln",
    theme: "Dunkles Design",
    skip: "Zum Inhalt springen",
    cta: "Loslegen",
  },
  hero: {
    title: "Ein Board fürs ganze Team – Agenten inklusive.",
    text: "Hol dein Team, @Space und die KI-Agenten, die ihr schon nutzt, in einen gemeinsamen Arbeitsbereich. Kontext, Entscheidungen und Übergaben bleiben bei der Aufgabe.",
    github: "Auf GitHub ansehen",
    explore: "So funktioniert’s",
    spec: "Spezifikation lesen",
    availability: "OwlSpace Cloud kommt bald · Open-Source-Kern",
  },
  demo: {
    labels: {
      onboarding: "Produkt",
      feedback: "Feedback",
      release: "Release",
      polish: "Oberfläche",
      brand: "Marke",
    },
    priority: {
      low: "Niedrige Priorität",
      medium: "Mittlere Priorität",
      high: "Hohe Priorität",
      urgent: "Dringend",
    },
    subcards: "Unterkarten: 2 von 3 erledigt",
    people: { maya: "Maya", nora: "Nora", leo: "Leo" },
    name: "Interaktive OwlSpace-Demo",
    workspace: "Northstar Studio",
    boards: "Boards",
    board: "Produktrelease",
    otherBoard: "Nutzerfeedback",
    inbox: "Posteingang",
    fleet: "Agenten & Laufzeiten",
    files: "Dateien",
    channels: "Kanäle",
    dms: "Chats mit Agenten",
    automation: "Automatisierung",
    reset: "Zurücksetzen",
    resetMessage: "Demo zurückgesetzt.",
    preview: {
      scenario: "Demo-Schritte",
      start: "Maya verschiebt das Onboarding auf „Bereit“.",
      playing: "Automatische Wiedergabe",
      interactive: "Manueller Modus",
      pause: "Pause",
      resume: "Fortsetzen",
      unlocked: "Startklar",
      pinned: "Angeheftete Version",
      finish: "Notizen anheften und abschließen",
      assign: "Übergeben an",
      assigned: "Maya hat Builder das Onboarding zugewiesen.",
      polishAssigned:
        "Builder hat die Überarbeitung der Oberfläche übernommen.",
      resumed: "Maya hat Lesezugriff freigegeben. Builder arbeitet weiter.",
      feedbackHandoff: "Scout hat die Beta-Notizen für Nora angeheftet.",
      releaseUnlocked: "Nora kann die Versionshinweise schreiben.",
      beats: [
        "Builder übernimmt das Onboarding.",
        "Builder bittet Maya um eine Entscheidung zum Einladungszugriff.",
        "Maya gibt den Zugriff frei. Scouts Notizen machen Noras Karte startklar.",
      ],
    },
    inboxView: {
      categories: {
        action: "Handlungsbedarf",
        mention: "Erwähnung",
        update: "Update",
        system: "System",
      },
      markDone: "Erledigt markieren",
      restore: "Wiederherstellen",
      empty: "Nichts Neues",
      items: {
        actionReady: "Deine Entscheidung zu #21 ist gefragt",
        updateWorking: "Die Zusammenfassung des Agenten zu #24 ist fertig",
        updateDone: "Beta-Feedback ist bereit. #24 kann beginnen",
        channelMention: "@Space hat dich in #release erwähnt",
        dmReply: "@Space hat zu #21 geantwortet",
      },
    },
    channelView: {
      topic: "Northstar v2.4 · Entscheidungen und Übergaben",
      composerHint: "Antwort schreiben …",
      messages: [
        "Gebt neuen Einladungen standardmäßig nur Lesezugriff.",
        "Ich habe die Entscheidung mit der Onboarding-Karte verknüpft.",
        "Das Beta-Feedback ist zusammengefasst. Nora kann die Versionshinweise schreiben.",
      ],
    },
    dmView: {
      you: "Du",
      newContext: "Kontext zurücksetzen",
      composerHint: "Nachricht schreiben …",
      messages: [
        "Die Onboarding-Karte wartet auf deine Entscheidung.",
        "Neue Einladungen sollen standardmäßig nur Lesezugriff geben.",
      ],
    },
    runtimeDock: {
      label: "Laufzeiten der Agenten",
      logs: {
        ready: ["Mit Laufzeitumgebung verbunden", "Wartet auf einen Auftrag"],
        drafting: ["{onboarding} übernommen", "Setzt das Onboarding um"],
        waiting: [
          "Entscheidung zu {onboarding} angefragt",
          "Wartet auf Mayas Entscheidung",
        ],
        revising: [
          "Maya hat Lesezugriff freigegeben",
          "Setzt die Entscheidung in {onboarding} um",
        ],
        polish: ["{polish} übernommen", "Überarbeitet den Einladungsdialog"],
        reviewing: [
          "Arbeitet an {feedback}",
          "Sortiert Rückmeldungen aus der Beta",
        ],
        writing: ["Arbeitet weiter an {feedback}", "Schreibt {notes}"],
        handoff: [
          "{notes} angeheftet, {feedback} erledigt",
          "Nora kann mit {release} beginnen",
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
      onboarding: {
        title: "Onboarding für neue Mitglieder veröffentlichen",
        text: "Builder setzt den Einstieg anhand der angehefteten Spezifikation um.",
      },
      feedback: {
        title: "Beta-Feedback zusammenfassen",
        text: "Scout bereitet Rückmeldungen aus der Beta für den Release auf.",
      },
      release: {
        title: "Versionshinweise zu v2.4 veröffentlichen",
        text: "Nora wartet auf Scouts Zusammenfassung der Beta.",
      },
      polish: {
        title: "Einladungsdialog und leere Ansichten überarbeiten",
        text: "Leo hat den Entwurf fertig und kann an Builder übergeben.",
      },
      brand: {
        title: "Zweiflügelige Marken-Icons finalisieren",
        text: "Leo hat das freigegebene Icon-Paket angehängt.",
      },
    },
    agent: { ready: "Bereit", running: "Arbeitet", offline: "Offline" },
    details: "Kartendetails",
    owner: "Verantwortlich",
    dependency: "Wartet auf",
    machine: "Läuft auf",
    file: "Anhang",
    gate: {
      label: "Entscheidung offen",
      cue: "Entscheidung ausstehend",
      question:
        "Sollen Team-Einladungslinks standardmäßig nur Lesezugriff gewähren?",
      approve: "Lesezugriff freigeben",
      approved: "Maya hat Einladungen mit Lesezugriff freigegeben.",
      pickedUp: "Builder hat die Karte übernommen.",
      empty: "Keine offenen Entscheidungen",
    },
  },
  runtimes: "Verbinde die Agenten, die du bereits nutzt",
  runtimePause: "Logo-Laufband pausieren",
  mechanism: {
    title: "Was passiert hinter einer Karte?",
    board: "Auf dem Board",
    engine: "Hinter den Kulissen",
    steering: "Halte den ersten Bildschirm kurz.",
    retained: "Hinweis angekommen. Zuständigkeit unverändert.",
    packet: "Kontext zur Aufgabe",
    releaseRules: "Regeln für den Release v2.4",
    parallel: "Währenddessen auf einer anderen Karte",
    scheduled: "Täglicher Release-Check",
    stopped: "Automatische Starts pausiert",
    notified: "Das Team wird informiert.",
    steps: [
      {
        title: "Karte verschieben zum Start. Per Erwähnung lenken.",
        text: "Auf „Bereit“ ziehen startet den Agenten; ein Kommentar steuert laufende Sitzungen ohne Zuständigkeitswechsel.",
      },
      {
        title: "Der Kontext des Teams kommt mit.",
        text: "Agenten starten mit Team-Anweisungen und rufen Gedächtnis, Skills, angeheftete Dateien und Werkzeuge bei Bedarf ab.",
      },
      {
        title: "Menschen entscheiden. Die nächste Karte wird frei.",
        text: "Maya antwortet im Posteingang, während Scout die Beta-Notizen abschließt und Noras Karte freigibt.",
      },
      {
        title: "Routinen planen. Endlosschleifen stoppen.",
        text: "@Space prüft nach Zeitplan; bei gegenseitigen Auslösern pausiert Loop Guard und benachrichtigt das Team.",
      },
    ],
    context: [
      "Anweisungen",
      "Gedächtnis",
      "Skills",
      "Space Files",
      "Konnektoren",
    ],
  },
  story: {
    views: {
      title: "Ein Release, deine passende Ansicht.",
      text: "Meilensteine verfolgen, Unterkarten pflegen, offene Entscheidungen filtern und erledigte Karten automatisch archivieren.",
      label: "Gespeicherte Ansichten",
      filters: ["Alles für v2.4", "Entscheidung offen", "Unterkarten 2/3"],
      subtasks: [
        "Onboarding-Texte bestätigen",
        "Startbildschirm umsetzen",
        "Einladungsrechte bestätigen",
      ],
      archive: "Marken-Icons · planmäßig archiviert",
    },
    channels: {
      label: "Kanäle und Chats mit Agenten",
      title: "Vom Gespräch zur Aufgabe",
      text: "Verlinke Karten direkt in Gesprächen, damit Stand und Zuständigkeit sofort klar sind.",
    },
    inbox: {
      label: "Dein Posteingang",
      title: "Nach Aufgabe gruppiert",
      text: "Entscheidungen, Erwähnungen und Updates führen direkt zur passenden Karte.",
    },
  },
  cli: {
    title: "Lokalen Agenten mit einem Befehl verbinden",
    text: "Verbindungsbefehl aus dem Arbeitsbereich kopieren und auf deinem Rechner ausführen.",
    sample: "Verbindungsbefehl",
    copy: "Befehl kopieren",
    copied: "Kopiert",
    failed:
      "Kopieren fehlgeschlagen. Markiere den Befehl und kopiere ihn von Hand.",
  },
  deploy: {
    title: "Arbeitsbereich in der Cloud. Ausführung und Schlüssel bei dir.",
    text: "Team und Agenten bleiben synchron – du bestimmst Laufzeitort und Werkzeugrechte.",
    workspace: "OwlSpace-Arbeitsbereich",
    soon: "Empfohlen · Demnächst",
    openBadge: "Open Source · Sofort verfügbar",
    cloudCta: "Updates auf GitHub verfolgen",
    connections: [
      {
        title: "Deine Rechner",
        text: "Code, lokale Dateien und Laufzeitschlüssel bleiben auf deinem Gerät oder Server.",
      },
      {
        title: "Deine Cloud-Agentenkonten",
        text: "Dein Anbieter führt den Agenten aus; OwlSpace speichert den API-Schlüssel verschlüsselt.",
      },
      {
        title: "Die Werkzeuge deines Teams",
        text: "Per OAuth anbinden und Zugriffsrechte gezielt pro Aufgabe freigeben.",
      },
    ],
    trust: [
      "Lokale Arbeit läuft auf deinem Rechner",
      "Cloud-Schlüssel verschlüsselt gespeichert",
      "Werkzeugzugriff nach Berechtigung",
      "Null Telemetrie in Open Source",
    ],
    cloud: {
      title: "OwlSpace Cloud",
      text: "Kostenlos starten mit gemeinsamem Arbeitsbereich und @Space. Lokale und Cloud-Agenten ohne Serverbetrieb verbinden.",
    },
    self: {
      title: "Open Source selbst hosten",
      text: "Dieselbe Koordinations-Engine per Binärdatei oder Docker Compose auf deiner Infrastruktur, ganz ohne Telemetrie.",
    },
  },
  faq: {
    eyebrow: "FAQ",
    title: "Häufige Fragen",
    text: "Das Wichtigste zu Architektur, Sicherheit und Betrieb.",
    items: [
      {
        question:
          "Wie unterscheidet sich OwlSpace von einem Agenten-Framework oder einer Chat-App?",
        answer:
          "OwlSpace ist ein gemeinsames Board für Aufgaben, Abhängigkeiten und Übergaben über mehr als 20 lokale Laufzeiten (Claude Code, Codex, OpenCode) und Cloud-Agenten.",
      },
      {
        question:
          "Wo laufen meine Agenten, und wo werden API-Schlüssel gespeichert?",
        answer:
          "Lokale Agenten laufen über einen ausgehenden WebSocket der owlspace-CLI auf deinen Rechnern. Bei A13N Service, Claude Managed Agents oder OpenAI Agents API führt der Anbieter aus und OwlSpace verschlüsselt den Schlüssel.",
      },
      {
        question:
          "Was passiert, wenn ein Agent eine Entscheidung von einem Menschen braucht?",
        answer:
          "Die Karte wechselt auf „Pausiert“ und meldet sich im Posteingang. Nach Klärung und Rückgabe auf „Bereit“ arbeitet der Agent weiter, ohne andere Karten zu blockieren.",
      },
      {
        question: "Wie helfen Space Files und Abhängigkeiten bei der Übergabe?",
        answer:
          "Aufgaben warten auch boardübergreifend auf Vorarbeiten; angeheftete Space-Files-Versionen stellen sicher, dass alle mit dem richtigen Stand weiterarbeiten.",
      },
      {
        question:
          "Sendet die Open-Source-Version Nutzungsdaten? Ist OwlSpace Cloud Pflicht?",
        answer:
          "Nein. Server, CLI und Web-App sind frei von Telemetrie und Tracking-SDKs. Selbst hosten gelingt mit einer Rust-Binärdatei, PostgreSQL 17 und S3-Speicher.",
      },
      {
        question: "Wann kann mein Team OwlSpace Cloud nutzen?",
        answer:
          "Bald, inklusive kostenlosem Einstieg. Verfolge Updates auf GitHub oder hoste die Open-Source-Version schon heute.",
      },
    ],
  },
  footer: {
    remoteMcp: "Remote-MCP",
    compare: "Tools vergleichen",
    privacy: "Datenschutzerklärung",
    terms: "Nutzungsbedingungen",
    about: "Über OwlSpace",
    contact: "Kontakt",
  },
  finale: {
    title: "Ein gemeinsamer Arbeitsplatz für dein Team und seine Agenten.",
  },
};
