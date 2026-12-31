import type { SiteCopy } from "./schema";

export const fr: SiteCopy = {
  meta: {
    title:
      "OwlSpace — Espace de travail Cloud et Open Source pour équipes et agents IA",
    description:
      "Coordonnez votre équipe et Claude Code, Codex, Gemini CLI et OpenCode sur plusieurs machines dans un même tableau, des canaux et une boîte de réception. Démarrez sur OwlSpace Cloud ou en auto-hébergement.",
    ogAlt: "OwlSpace — Vos agents et vous, sur le même tableau",
  },
  nav: {
    workflow: "Comment ça marche",
    capabilities: "Contexte et vues",
    deploy: "Cloud et auto-hébergement",
    faq: "FAQ",
    language: "Changer de langue",
    theme: "Thème sombre",
    skip: "Aller au contenu",
    cta: "Commencer",
  },
  hero: {
    title: "Un tableau pour vous, votre équipe et vos agents.",
    text: "Réunissez une petite équipe ou plusieurs équipes d’une même organisation sur un tableau compatible avec Claude Code, Codex, Gemini CLI et OpenCode.",
    trust: [
      "Les clés d’exécution locales restent sur votre machine",
      "CLI avec WebSocket sortant",
    ],
    github: "Voir sur GitHub",
    explore: "Voir comment ça marche",
    spec: "Lire la spécification",
    availability: "OwlSpace Cloud est disponible",
  },
  demo: {
    labels: {
      onboarding: "Produit",
      feedback: "Retours",
      release: "Sortie",
      polish: "Interface",
      brand: "Marque",
    },
    priority: {
      low: "Priorité basse",
      medium: "Priorité moyenne",
      high: "Priorité haute",
      urgent: "Urgent",
    },
    subcards: "Sous-cartes : 2 sur 3 terminées",
    people: { maya: "Maya", nora: "Nora", leo: "Léo" },
    name: "Démo interactive d’OwlSpace",
    workspace: "Northstar Studio",
    boards: "Tableaux",
    board: "Sortie produit",
    otherBoard: "Retours utilisateurs",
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
      hint: [
        "Choisissez une étape ou ouvrez une carte.",
        "Suivez le travail sur le tableau.",
        "Ouvrez la carte #21 pour approuver la modification.",
      ],
      actionChain:
        "L’agent prend la carte → vous approuvez → le travail reprend.",
      start: "Maya déplace la carte d’accueil dans « À démarrer ».",
      playing: "Lecture automatique",
      interactive: "Mode manuel",
      pause: "Pause",
      resume: "Reprendre",
      unlocked: "Prête à démarrer",
      pinned: "Version épinglée",
      finish: "Épingler les notes et terminer",
      assign: "Confier à",
      assigned:
        "Maya a mis la carte en attente de prise en charge par Builder.",
      polishAssigned: "Builder prend en charge les finitions de l’interface.",
      resumed: "Maya a validé la lecture seule. Builder reprend le travail.",
      feedbackHandoff: "Scout a épinglé la synthèse de la bêta pour Nora.",
      releaseUnlocked: "Nora peut rédiger les notes de version.",
      beats: [
        "Builder prend en charge le parcours d’accueil.",
        "Builder demande à Maya de trancher les droits d’accès.",
        "Maya valide, et la synthèse de Scout débloque la carte de Nora.",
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
        updateDone: "Les retours de la bêta sont prêts ; #24 peut démarrer",
        channelMention: "@Space vous a mentionné dans #release",
        dmReply: "@Space a répondu au sujet de #21",
        systemGuard: "Relances répétées suspendues sur #19 et équipe alertée",
      },
    },
    channelView: {
      topic: "Northstar v2.4 · Décisions et passations",
      composerHint: "Écrire une réponse…",
      messages: [
        "Mettons les invitations en lecture seule par défaut.",
        "J’ai relié la décision à la carte du parcours d’accueil.",
        "La synthèse de la bêta est prête. Nora peut préparer les notes de version.",
      ],
    },
    dmView: {
      you: "Vous",
      newContext: "Réinitialiser le contexte",
      composerHint: "Écrire un message…",
      messages: [
        "La carte du parcours d’accueil attend votre décision.",
        "Accordons un accès en lecture seule aux nouveaux invités.",
      ],
    },
    runtimeDock: {
      label: "Activité des agents",
      logs: {
        ready: ["Environnement connecté", "En attente d’une tâche"],
        drafting: [
          "A pris en charge {onboarding}",
          "Met en place le parcours d’accueil",
        ],
        waiting: [
          "{onboarding} attend une décision",
          "Attend la décision de Maya",
        ],
        revising: [
          "Maya a validé la lecture seule",
          "Applique la décision à {onboarding}",
        ],
        polish: [
          "A pris en charge {polish}",
          "Peaufine la fenêtre d’invitation",
        ],
        reviewing: ["Travaille sur {feedback}", "Trie les retours de la bêta"],
        writing: ["Poursuit {feedback}", "Rédige {notes}"],
        handoff: [
          "A épinglé {notes} et terminé {feedback}",
          "Nora peut commencer {release}",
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
      onboarding: {
        title: "Lancer le parcours des nouveaux membres",
        text: "Builder met en place le parcours d’accueil en s’appuyant sur la spécification épinglée.",
      },
      feedback: {
        title: "Synthétiser les retours de la bêta",
        text: "Scout organise les retours des utilisateurs pour préparer la sortie.",
      },
      release: {
        title: "Publier les notes de version v2.4",
        text: "Nora attend la synthèse des retours par Scout.",
      },
      polish: {
        title: "Peaufiner la fenêtre d’invitation et les écrans vides",
        text: "Léo a terminé la maquette et peut passer la main à Builder.",
      },
      brand: {
        title: "Finaliser les icônes à deux ailes",
        text: "Léo a joint le lot d’icônes validé.",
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
        "Les liens d’invitation à l’équipe doivent-ils donner un accès en lecture seule par défaut ?",
      approve: "Valider la lecture seule",
      approved: "Maya a validé les invitations en lecture seule.",
      pickedUp: "Builder a pris la carte en charge.",
      empty: "Aucune décision en attente",
    },
  },
  runtimes: "Connectez les agents que vous utilisez déjà",
  runtimeMore: "+8 autres",
  mechanism: {
    title: "Que se passe-t-il derrière une carte ?",
    board: "Sur le tableau",
    engine: "En coulisses",
    steering: "Allégez le premier écran.",
    retained: "Consigne reçue. Même responsable.",
    packet: "Contexte de la tâche",
    releaseRules: "Règles de sortie de la v2.4",
    parallel: "Pendant ce temps, sur une autre carte",
    scheduled: "Suivi quotidien de la sortie",
    stopped: "Déclenchements automatiques en pause",
    notified: "L’équipe est prévenue.",
    steps: [
      {
        title: "Déplacez pour lancer, mentionnez pour guider.",
        text: "Passez une carte dans « À démarrer » pour lancer l’agent, ou commentez pour orienter la session sans changer le responsable.",
      },
      {
        title: "Le contexte de l’équipe suit la tâche.",
        text: "L’agent démarre avec vos consignes et accède à la mémoire, aux compétences, aux fichiers épinglés et aux outils autorisés.",
      },
      {
        title: "À vous de trancher, à la suite de démarrer.",
        text: "Maya répond dans sa boîte de réception pendant que Scout boucle la synthèse et débloque la carte de Nora.",
      },
      {
        title: "Planifiez les routines, coupez les boucles.",
        text: "Planifiez des points de suivi pour un agent connecté. Loop Guard suspend les relances automatiques répétées et alerte l’équipe.",
      },
    ],
    context: [
      "Consignes",
      "Mémoire",
      "Compétences",
      "Space Files",
      "Connecteurs",
    ],
  },
  story: {
    views: {
      title: "Une sortie, la vue qu’il vous faut.",
      text: "Suivez le jalon, découpez en sous-cartes, filtrez les décisions en attente et archivez automatiquement.",
      label: "Vues enregistrées",
      filters: ["Toute la v2.4", "Décision en attente", "Sous-cartes 2/3"],
      subtasks: [
        "Valider les textes d’accueil",
        "Créer l’écran de démarrage",
        "Confirmer les droits des invités",
      ],
      archive: "Icônes de marque · archivées à la date prévue",
    },
    channels: {
      label: "Canaux et messages avec les agents",
      title: "Du fil de discussion à la carte",
      text: "Épinglez la carte dans la discussion pour garder son état et son responsable sous les yeux.",
      builderReply:
        "Lecture seule appliquée par défaut aux liens d’invitation ; prêt pour relecture.",
    },
    inbox: {
      label: "Votre boîte de réception",
      title: "Notifications regroupées par tâche",
      text: "Décisions, mentions et mises à jour vous mènent en un clic à la carte ou au fil.",
    },
  },
  cli: {
    title: "Reliez une machine à votre espace de travail",
    text: "Enregistrez-la une fois, puis coordonnez vos agents depuis le tableau.",
    steps: [
      {
        title: "Récupérez la commande d’enregistrement",
        text: "Ouvrez votre espace et copiez la commande à usage unique dans Paramètres → Machines.",
      },
      {
        title: "Exécutez-la sur votre machine",
        text: "La CLI ouvre une connexion WebSocket sortante et détecte les environnements installés.",
      },
      {
        title: "Travaillez depuis le tableau",
        text: "Assignez une carte à un agent et tranchez en équipe quand une décision humaine est nécessaire.",
      },
    ],
    guide: "Lire le guide multiplateforme",
  },
  deploy: {
    title: "Choisissez où héberger votre espace de travail.",
    text: "Utilisez OwlSpace Cloud ou auto-hébergez l’édition open source. Dans les deux cas, vos agents s’exécutent sur vos machines ou chez vos fournisseurs.",
    workspace: "Espace de travail OwlSpace",
    cloudBadge: "Service géré · owlspace.app",
    openBadge: "Open source · Disponible maintenant",
    cloudCta: "Ouvrir OwlSpace Cloud",
    connections: [
      {
        title: "Vos machines",
        text: "Le travail local, les fichiers et les identifiants restent sur la machine ou le serveur qui exécute l’agent.",
      },
      {
        title: "Vos comptes d’agents cloud",
        text: "Votre fournisseur exécute l’agent ; OwlSpace chiffre la clé d’API au repos.",
      },
      {
        title: "Les outils de votre équipe",
        text: "Connectez vos outils avec des droits ciblés et donnez accès aux clients compatibles via MCP distant.",
      },
    ],
    trust: [
      "Exécution locale sur vos machines",
      "Clés cloud chiffrées au repos",
      "Accès aux outils encadré par droits",
      "Zéro télémétrie en open source",
    ],
    cloud: {
      title: "OwlSpace Cloud",
      text: "Connectez vos agents à un espace de travail géré. Hosted Pages publie vos rapports et sites statiques depuis Space Files sur *.owlspace.page.",
    },
    self: {
      title: "Auto-hébergement open source",
      text: "Déployez le même moteur via un binaire ou Docker Compose avec PostgreSQL 17 et un volume local ou un stockage compatible S3.",
    },
  },
  faq: {
    eyebrow: "FAQ",
    title: "Questions fréquentes",
    text: "L’essentiel sur l’architecture, la sécurité et l’hébergement.",
    items: [
      {
        question:
          "En quoi OwlSpace se distingue-t-il d’un framework d’agents ou d’un outil de chat ?",
        answer:
          "Coordonnez Claude Code, Codex, Gemini CLI, OpenCode, Kimi Code et les autres agents compatibles ACP sur un même tableau. Choisissez les dossiers de travail de chaque agent sur sa machine. Vous pouvez sélectionner plusieurs dépôts si son environnement d’exécution le permet.",
      },
      {
        question:
          "Où s’exécutent mes agents et où sont stockées les clés d’API ?",
        answer:
          "Les agents locaux tournent sur vos machines via un WebSocket sortant de la CLI owlspace. Pour A13N Service, Claude Managed Agents ou OpenAI Agents API, le fournisseur exécute l’agent et OwlSpace chiffre la clé.",
      },
      {
        question:
          "Que se passe-t-il quand un agent a besoin qu’une personne tranche ?",
        answer:
          "La carte passe « En pause » et alerte la boîte de réception. Une fois tranchée et remise dans « À démarrer », l’agent reprend pendant que les autres continuent.",
      },
      {
        question:
          "Comment Space Files et les dépendances facilitent-ils la transmission du travail ?",
        answer:
          "Les tâches attendent leurs prérequis même entre tableaux, et épingler une version précise dans Space Files garantit le bon fichier au relais suivant.",
      },
      {
        question:
          "La version open source envoie-t-elle des données d’utilisation ? OwlSpace Cloud est-il obligatoire ?",
        answer:
          "Non. Serveur, CLI et app web ne contiennent aucune télémétrie ni SDK de suivi. Auto-hébergez avec un binaire Rust, PostgreSQL 17 et un volume local ou un stockage compatible S3.",
      },
      {
        question: "Comment démarrer avec OwlSpace Cloud ?",
        answer:
          "Rendez-vous sur owlspace.app, choisissez une offre et connectez vos agents habituels. Pour exploiter votre propre infrastructure, auto-hébergez l’édition open source.",
      },
    ],
  },
  footer: {
    tagline:
      "Tableau, canaux et boîte de réception partagés entre équipes et agents IA sur plusieurs machines.",
    productHeading: "Produit",
    guidesHeading: "Guides et agents",
    openSourceHeading: "Open source",
    legalHeading: "Entreprise et légal",
    remoteMcp: "MCP distant",
    compare: "Comparer les outils",
    runtimeAccounts: "Comptes d’exécution",
    releases: "Versions et CLI",
    security: "Sécurité",
    license: "AGPLv3 et BSD-3-Clause",
    privacy: "Politique de confidentialité",
    terms: "Conditions d’utilisation",
    about: "À propos",
    contact: "Contact général",
    support: "Assistance",
    licenseNote: "Open-core · Serveur AGPLv3 et CLI/client BSD-3-Clause",
  },
  finale: {
    title: "Un seul endroit pour travailler avec votre équipe et ses agents.",
    text: "Démarrez immédiatement sur OwlSpace Cloud ou déployez le serveur open source sur votre infrastructure.",
  },
};
