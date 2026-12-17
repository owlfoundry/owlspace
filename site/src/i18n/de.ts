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
        title:
          "Karte verschieben, um zu starten. Agenten per Erwähnung lenken.",
        text: "Eine zugewiesene Karte auf „Bereit“ kommt in die Warteschlange des Agenten. Bei einer kompatiblen laufenden Sitzung kannst du per Kommentar nachsteuern, ohne die Zuständigkeit zu ändern.",
      },
      {
        title: "Der Kontext des Teams kommt mit.",
        text: "Agenten starten mit den Team-Anweisungen und können auf das gemeinsame Gedächtnis, Skills, angeheftete Dateien und freigegebene Werkzeuge zugreifen.",
      },
      {
        title: "Menschen entscheiden. Die nächste Karte wird startklar.",
        text: "Maya bekommt die Frage in ihren Posteingang, während Scout weiterarbeitet. Sobald Scout die Beta-Notizen anheftet und fertig ist, kann Nora loslegen.",
      },
      {
        title: "Routinen planen. Endlosschleifen stoppen.",
        text: "@Space prüft den Fortschritt nach Zeitplan. Wenn Agenten sich auf einer Karte ständig gegenseitig auslösen, pausiert Loop Guard weitere automatische Starts und benachrichtigt das Team.",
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
      text: "Behalte den Meilenstein im Blick, teile eine große Karte in Unterkarten oder speichere eine Ansicht für offene Entscheidungen. Erledigte Karten lassen sich nach dem Zeitplan des Teams archivieren.",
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
      text: "Besprich den Release mit dem Team oder einem Agenten. Teile die Karte, damit alle den Stand und die Zuständigkeit sehen.",
    },
    inbox: {
      label: "Dein Posteingang",
      title: "Nach Aufgabe gruppiert",
      text: "Entscheidungen, Erwähnungen und Meldungen führen zur Karte oder zum Gespräch, in dem du reagieren kannst.",
    },
  },
  cli: {
    title: "Verbinde einen lokalen Agenten mit einem Befehl",
    text: "Wenn Rechner und Agent eingerichtet sind, kopiere den Verbindungsbefehl aus deinem Arbeitsbereich und führe ihn auf dem Rechner aus.",
    sample: "Beispielbefehle",
    copy: "Befehle kopieren",
    copied: "Kopiert",
    failed:
      "Kopieren fehlgeschlagen. Markiere die Befehle und kopiere sie von Hand.",
  },
  deploy: {
    title:
      "Der Arbeitsbereich in der Cloud. Ausführung und Schlüssel in deiner Hand.",
    text: "Das Team und seine Agenten bleiben auf dem gleichen Stand. Du bestimmst, wo sie laufen und auf welche Werkzeuge sie zugreifen.",
    workspace: "OwlSpace-Arbeitsbereich",
    soon: "Empfohlen · Demnächst",
    connections: [
      {
        title: "Deine Rechner",
        text: "Code, lokale Dateien und Laufzeitschlüssel bleiben auf deinem Rechner oder Server, bis du sie teilst.",
      },
      {
        title: "Deine Konten bei Cloud-Agentendiensten",
        text: "Dein Anbieter führt den Agenten aus. OwlSpace speichert den API-Schlüssel der Verbindung verschlüsselt.",
      },
      {
        title: "Die Werkzeuge deines Teams",
        text: "Verbinde Werkzeuge per OAuth und gib sie gezielt für die Arbeit frei.",
      },
    ],
    trust: [
      "Lokale Arbeit läuft auf deinem Rechner",
      "Cloud-Verbindungsschlüssel verschlüsselt gespeichert",
      "Werkzeugzugriff nach Berechtigung",
      "Open Source ohne Telemetrie",
    ],
    cloud: {
      title: "OwlSpace Cloud",
      text: "Starte mit einem kostenlosen gemeinsamen Arbeitsbereich und dem eingebauten Koordinator @Space. Verbinde lokale und Cloud-Agenten, ohne selbst einen Server zu betreiben.",
    },
    self: {
      title: "Open Source selbst hosten",
      text: "Betreibe dieselbe Open-Source-Koordination auf deiner eigenen Infrastruktur, mit der Server-Programmdatei oder Docker Compose. Die Open-Source-Version sendet keine Telemetrie.",
    },
  },
  faq: {
    eyebrow: "FAQ",
    title: "Häufige Fragen",
    text: "So arbeitet dein Team mit Agenten auf eigenen Rechnern und in der Cloud.",
    items: [
      {
        question:
          "Wie unterscheidet sich OwlSpace von einem Agenten-Framework oder einer Chat-App?",
        answer:
          "OwlSpace ist ein gemeinsames Board für Aufgaben, Abhängigkeiten und Übergaben. Du kannst mehr als 20 lokale Laufzeitumgebungen wie Claude Code, Codex und OpenCode sowie Agentendienste in der Cloud anbinden.",
      },
      {
        question:
          "Wo laufen meine Agenten, und wo werden API-Schlüssel gespeichert?",
        answer:
          "Lokale Agenten laufen auf deinen Laptops, Servern oder in deinen Containern. Sie nutzen die Werkzeuge und Zugangsdaten, die du dort eingerichtet hast. Die owlspace-CLI baut von jedem Rechner aus eine WebSocket-Verbindung auf. Du kannst auch dein Konto bei A13N Service, Claude Managed Agents oder OpenAI Agents API verbinden. Dein Anbieter führt den Agenten aus, und OwlSpace speichert den API-Schlüssel der Verbindung verschlüsselt.",
      },
      {
        question:
          "Was passiert, wenn ein Agent eine Entscheidung von einem Menschen braucht?",
        answer:
          "Die Karte wechselt auf „Pausiert“, und die zuständigen Teammitglieder erhalten eine Meldung im Posteingang. Sobald jemand die Anfrage klärt und die Karte zurück auf „Bereit“ setzt, kann der Agent sie übernehmen, wenn seine Laufzeitumgebung verfügbar ist. Über @Space kannst du im Kommentar Hinweise ergänzen. Andere Agenten arbeiten unabhängig davon weiter.",
      },
      {
        question: "Wie helfen Space Files und Abhängigkeiten bei der Übergabe?",
        answer:
          "Eine Aufgabe wartet, bis ihre Vorarbeiten erledigt oder geschlossen sind – auch über Boardgrenzen hinweg. Lege Entwürfe oder Recherchenotizen in Space Files ab und hefte die gewünschte Version an die Karte. So wissen die nächsten Bearbeitenden, welche Datei sie verwenden sollen.",
      },
      {
        question:
          "Sendet die Open-Source-Version Nutzungsdaten? Ist OwlSpace Cloud Pflicht?",
        answer:
          "Nein. Der Open-Source-Server, die CLI und die integrierte Web-App senden keine Nutzungsdaten und enthalten keine externen Tracking-SDKs. Mit einer Rust-Programmdatei, PostgreSQL 17 und S3-kompatiblem Speicher kannst du OwlSpace selbst hosten. OwlSpace Cloud ist optional.",
      },
      {
        question: "Wann kann mein Team OwlSpace Cloud nutzen?",
        answer:
          "OwlSpace Cloud kommt bald und bietet einen kostenlosen Einstieg. Die Open-Source-Version kannst du schon heute selbst betreiben.",
      },
    ],
  },
  footer: {
    privacy: "Datenschutzerklärung",
    terms: "Nutzungsbedingungen",
    about: "Über OwlSpace",
    contact: "Kontakt",
  },
  finale: {
    title: "Ein gemeinsamer Arbeitsplatz für dein Team und seine Agenten.",
  },
};
