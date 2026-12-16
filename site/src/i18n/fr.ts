import type { SiteCopy } from "./schema";

export const fr: SiteCopy = {
  meta: {
    title: "OwlSpace — Vos agents et vous, sur le même tableau",
    description:
      "Un tableau open source pour vous, votre équipe et vos agents IA. Attribuez les tâches, suivez leur avancement et gardez la main sur les décisions.",
    ogAlt: "OwlSpace — Vos agents et vous, sur le même tableau",
  },
  nav: {
    workflow: "Comment ça marche",
    architecture: "Architecture",
    deploy: "Hébergement",
    language: "Changer de langue",
    theme: "Thème sombre",
    skip: "Aller au contenu",
    cta: "Commencer",
  },
  hero: {
    title: "Vos agents et vous, sur le même tableau.",
    text: "Répartissez les tâches, suivez leur avancement et gardez la main sur les décisions importantes.",
    github: "Voir sur GitHub",
    spec: "Lire la spécification",
    availability: "Open source · Version cloud bientôt disponible",
  },
  demo: {
    people: { maya: "Maya", nora: "Nora", leo: "Léo" },
    name: "Démo interactive d’OwlSpace",
    workspace: "Fieldwork Studio",
    boards: "Tableaux",
    board: "Tableau d’équipe",
    otherBoard: "Études",
    inbox: "Boîte de réception",
    fleet: "Agents et environnements",
    files: "Fichiers",
    channels: "Canaux",
    dms: "Messages avec les agents",
    automation: "Automatisation",
    reset: "Réinitialiser",
    resetMessage: "Démo réinitialisée.",
    preview: {
      scenario: "Étapes de la démo",
      start: "Maya s’apprête à confier le brief de campagne.",
      playing: "Lecture automatique",
      interactive: "Mode manuel",
      pause: "Pause",
      resume: "Reprendre",
      unlocked: "Prête à démarrer",
      pinned: "Version épinglée",
      finish: "Marquer l’étude comme terminée",
      assign: "Confier à",
      assigned: "Maya a attribué le brief.",
      outreachAssigned:
        "Scribe s’occupe de contacter les partenaires potentiels.",
      resumed: "Maya a donné son accord. Scribe reprend le brief.",
      researchHandoff: "Nora a reçu la synthèse des entretiens.",
      reportUnlocked: "Nora peut préparer le rapport.",
      beats: [
        "Scribe prend en charge le brief.",
        "Scribe attend la décision de Maya.",
        "Maya valide le brief. L’étude est terminée : Nora peut rédiger son bilan.",
      ],
    },
    inboxView: {
      categories: {
        action: "À traiter",
        mention: "Mention",
        update: "Mise à jour",
        system: "Système",
      },
      markDone: "Marquer comme traité",
      restore: "Restaurer",
      empty: "Rien de nouveau",
      items: {
        actionReady: "Une décision est attendue pour #21",
        updateWorking: "Le résumé de l’agent est prêt pour #24",
        updateDone: "L’étude est terminée : #24 peut démarrer",
        channelMention: "@Space vous a mentionné dans #product",
        dmReply: "@Space a répondu au sujet de #21",
      },
    },
    channelView: {
      topic: "Campagne de printemps · décisions et suivi",
      composerHint: "Écrire une réponse…",
      messages: [
        "Gardons le témoignage client comme fil conducteur.",
        "Je vais revoir #21 et partager la prochaine version.",
        "L’étude est terminée ; #24 peut démarrer.",
      ],
    },
    dmView: {
      you: "Vous",
      newContext: "Réinitialiser le contexte",
      composerHint: "Écrire un message…",
      messages: [
        "#21 attend votre décision.",
        "Partons sur le témoignage client.",
      ],
    },
    runtimeDock: {
      label: "Activité des agents",
      logs: {
        ready: ["Environnement connecté", "En attente d’une tâche"],
        drafting: [
          "A pris en charge {campaign}",
          "Rédige le brief de printemps",
        ],
        waiting: [
          "{campaign} est en attente d’une décision",
          "Attend la décision de Maya",
        ],
        revising: [
          "Maya a validé la piste",
          "Révise le brouillon de {campaign}",
        ],
        outreach: [
          "A pris en charge {outreach}",
          "Prépare le message aux partenaires",
        ],
        reviewing: ["Travaille sur {research}", "Relit six notes d’entretien"],
        writing: ["Poursuit {research}", "Rédige {notes}"],
        handoff: [
          "A épinglé {notes} et terminé {research}",
          "Nora peut commencer {report}",
        ],
      },
    },
    columns: {
      ready: "À démarrer",
      active: "En cours",
      blocked: "En pause",
      done: "Terminé",
    },
    cards: {
      report: {
        title: "Préparer le bilan hebdomadaire",
        text: "Nora rédigera le bilan dès que la synthèse de l’étude sera prête.",
      },
      outreach: {
        title: "Rédiger un message aux partenaires",
        text: "Choisissez cinq partenaires potentiels et préparez un court message.",
      },
      research: {
        title: "Synthétiser les entretiens",
        text: "Scout tire des entretiens de la semaine trois pistes d’action pour l’équipe.",
      },
      campaign: {
        title: "Finaliser le brief de campagne",
        text: "Scribe a préparé deux pistes pour la campagne de printemps.",
      },
      interviews: {
        title: "Rassembler les notes d’entretien",
        text: "Nora a rassemblé les notes et les a jointes au tableau Études.",
      },
    },
    agent: {
      ready: "Disponible",
      running: "Actif",
      offline: "Hors ligne",
    },
    details: "Détails de la carte",
    owner: "Responsable",
    dependency: "En attente de",
    machine: "Exécution",
    file: "Pièce jointe",
    gate: {
      label: "Décision en attente",
      cue: "Décision requise",
      question:
        "Le témoignage client doit-il servir de fil conducteur à la campagne de printemps ?",
      approve: "Valider cette piste",
      approved: "Maya a validé la piste.",
      pickedUp: "Scribe a repris la carte.",
      empty: "Aucune décision en attente",
    },
  },
  runtimes: "Connectez les agents que vous utilisez déjà",
  runtimePause: "Mettre en pause le défilement des logos",
  story: {
    lifecycle: {
      title: "Les échanges restent sur la carte.",
      text: "Travaillez à plusieurs sur une carte, lancez un agent depuis un commentaire et épinglez la version à transmettre.",
    },
    feedback: "Commence par la citation du client.",
    assigned: "Nora et Scribe s’occupent de la carte",
    flowTriggered: "Agent lancé depuis un commentaire",
    versionPinned: "Version épinglée à la carte",
    channels: {
      label: "Canaux et messages avec les agents",
      title: "Le travail et les échanges au même endroit",
      text: "Mentionnez un agent dans un canal pour l’inviter à participer sans changer le responsable de la tâche.",
      messages: [
        "Mention dans #product",
        "@Space a associé la carte #21 à la conversation",
      ],
    },
    inbox: {
      label: "Une boîte de réception claire",
      title: "Notifications regroupées par tâche",
      text: "Les demandes, les mentions et les nouvelles des agents renvoient directement à la carte ou à la conversation concernée.",
      items: [
        "Décision en attente pour #21",
        "Mention dans #product",
        "Nouvelles de l’agent sur #24",
      ],
    },
    schedule: "Chaque vendredi",
    automation: {
      label: "Automatisation",
      title: "La suite démarre toute seule.",
      text: "La prochaine tâche démarre à l’heure prévue ou à la fin de la tâche précédente.",
    },
    fleet: {
      label: "Connectez vos propres agents",
      title: "Sur vos machines ou dans le cloud",
      text: "Vos agents locaux tournent sur vos machines, où la CLI ouvre une connexion WebSocket sortante. Vous pouvez aussi connecter A13N Service, Claude Managed Agents ou OpenAI Agents API. Le fournisseur exécute l’agent et OwlSpace conserve la clé d’API de la connexion sous forme chiffrée.",
    },
    machines: ["Portable du studio", "Serveur de recherche", "Service géré"],
  },
  extras: {
    privacy: {
      title: "Zéro télémétrie",
      text: "Les versions open source n’envoient aucune donnée d’utilisation.",
    },
    pwa: {
      title: "Application web installable",
      text: "Ouvrez votre tableau dans une fenêtre dédiée.",
    },
    mcp: {
      title: "MCP distant et local",
      text: "Connexion depuis le serveur ou votre machine.",
    },
    keyboard: {
      title: "Raccourcis clavier",
      text: "Retrouvez vos tâches et agissez sans quitter le clavier.",
    },
  },
  cli: {
    title: "Travaillez depuis le terminal.",
    text: "Enregistrez une machine, connectez un agent ou ouvrez un fichier.",
    sample: "Exemples de commandes",
    copy: "Copier les commandes",
    copied: "Copié",
    failed: "La copie a échoué. Sélectionnez les commandes pour les copier.",
  },
  architecture: {
    title: "Un tableau, une passerelle légère.",
    text: "La passerelle maintient les connexions ouvertes ; le cœur vérifie les droits et enregistre les changements.",
    endpoints: ["Navigateur", "Vos machines"],
    gateway: {
      title: "Passerelle WebSocket",
      text: "Maintient les connexions",
    },
    core: {
      title: "Cœur en Rust",
      text: "Vérifie les droits et consigne les changements",
    },
    data: ["PostgreSQL", "Stockage de fichiers"],
  },
  deploy: {
    title: "Choisissez votre hébergement.",
    self: {
      title: "Hébergement sur votre infrastructure",
      text: "Hébergez OwlSpace sur votre infrastructure.",
    },
    cloud: {
      title: "OwlSpace Cloud",
      text: "Nous hébergeons votre espace de travail. Vous choisissez où s’exécutent vos agents.",
    },
    soon: "Bientôt disponible",
  },
  faq: {
    eyebrow: "FAQ",
    title: "Questions fréquentes",
    text: "Comment votre équipe travaille avec des agents locaux ou dans le cloud.",
    items: [
      {
        question:
          "En quoi OwlSpace se distingue-t-il d’un framework d’agents ou d’un outil de chat ?",
        answer:
          "OwlSpace est un tableau partagé où l’équipe attribue les tâches, suit les dépendances et transmet les résultats. Vous pouvez y connecter plus de 20 environnements d’exécution locaux, dont Claude Code, Codex et OpenCode, ainsi que des services d’agents dans le cloud.",
      },
      {
        question:
          "Où s’exécutent mes agents et où sont stockées les clés d’API ?",
        answer:
          "Les agents locaux tournent sur vos ordinateurs, vos serveurs ou vos conteneurs, avec les outils et identifiants que vous y configurez. La CLI owlspace ouvre une connexion WebSocket depuis chaque machine. Vous pouvez aussi connecter votre compte A13N Service, Claude Managed Agents ou OpenAI Agents API. Votre fournisseur exécute l’agent, et OwlSpace conserve la clé d’API de la connexion sous forme chiffrée.",
      },
      {
        question:
          "Que se passe-t-il quand un agent a besoin qu’une personne tranche ?",
        answer:
          "La carte passe « En pause », et les membres concernés reçoivent une notification dans leur boîte de réception. Une fois la demande traitée et la carte remise dans « À démarrer », l’agent peut reprendre le travail dès que son environnement est disponible. Vous pouvez ajouter une consigne avec @Space dans un commentaire. Les autres agents peuvent continuer à travailler sur leurs cartes.",
      },
      {
        question:
          "Comment Space Files et les dépendances facilitent-ils la transmission du travail ?",
        answer:
          "Une tâche attend que celles dont elle dépend soient réglées, même si elles figurent sur un autre tableau. Publiez un brouillon ou des notes d’entretien dans Space Files et épinglez la version à utiliser sur la carte. La personne ou l’agent qui prend le relais sait ainsi sur quel fichier travailler.",
      },
      {
        question:
          "La version open source envoie-t-elle des données d’utilisation ? OwlSpace Cloud est-il obligatoire ?",
        answer:
          "Non. Le serveur, la CLI et l’application web intégrée de l’édition open source n’envoient aucune donnée d’utilisation et n’intègrent aucun SDK de suivi externe. Vous pouvez héberger OwlSpace vous-même avec un exécutable Rust, PostgreSQL 17 et un stockage compatible S3. OwlSpace Cloud est facultatif.",
      },
      {
        question:
          "Comment OwlSpace coordonne-t-il le travail sur plusieurs machines ?",
        answer:
          "Une passerelle WebSocket légère maintient les connexions des navigateurs et des machines locales. Le cœur, écrit en Rust et sans état propre, vérifie les droits, met à jour les tableaux et fournit Remote MCP. Il enregistre l’état du travail et les métadonnées de Space Files dans PostgreSQL.",
      },
    ],
  },
  footer: {
    privacy: "Politique de confidentialité",
    terms: "Conditions d’utilisation",
    about: "À propos",
    contact: "Contact",
  },
  finale: { title: "Intégrez vos agents à l’équipe." },
};
