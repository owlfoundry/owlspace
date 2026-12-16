import type { SiteCopy } from "./schema";

export const fr: SiteCopy = {
  meta: {
    title: "OwlSpace — Vos agents et vous, sur le même tableau",
    description:
      "Un espace partagé pour votre équipe, @Space et les agents IA que vous utilisez déjà. Les décisions, le contexte et les passations suivent le travail. OwlSpace Cloud arrive bientôt.",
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
    title: "Un tableau pour toute l’équipe, agents compris.",
    text: "Réunissez votre équipe, @Space et vos agents IA habituels. Le contexte, les décisions et les passations restent liés aux tâches.",
    github: "Voir sur GitHub",
    explore: "Voir comment ça marche",
    spec: "Lire la spécification",
    availability: "OwlSpace Cloud bientôt disponible · Cœur open source",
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
  runtimePause: "Mettre en pause le défilement des logos",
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
        title:
          "Déplacez la carte pour lancer le travail, mentionnez pour le guider.",
        text: "Une carte attribuée passe dans « À démarrer » et rejoint la file de l’agent. Un commentaire peut guider une session compatible sans changer le responsable.",
      },
      {
        title: "Le contexte de l’équipe suit la tâche.",
        text: "L’agent reçoit les consignes de l’équipe et peut consulter la mémoire partagée, les compétences, les fichiers épinglés et les outils autorisés au besoin.",
      },
      {
        title: "À vous de trancher, à la suite de démarrer.",
        text: "Maya reçoit la question dans sa boîte de réception pendant que Scout avance. Quand Scout épingle la synthèse de la bêta et termine, Nora peut commencer sa carte.",
      },
      {
        title: "Planifiez les routines, coupez les boucles.",
        text: "@Space fait le point aux heures prévues. Si des agents se relancent en boucle sur une carte, Loop Guard suspend les prochains déclenchements automatiques et alerte l’équipe.",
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
      text: "Suivez l’objectif de la version, découpez une carte en sous-cartes ou enregistrez une vue des décisions en attente. L’équipe fixe le délai d’archivage des cartes terminées.",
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
      text: "Discutez de la sortie avec votre équipe ou un agent. Partagez la carte pour que chacun voie son état et qui s’en charge.",
    },
    inbox: {
      label: "Votre boîte de réception",
      title: "Notifications regroupées par tâche",
      text: "Décisions, mentions et nouvelles des agents ouvrent la carte ou le fil où vous pouvez agir.",
    },
  },
  cli: {
    title: "Connectez un agent local avec une commande",
    text: "Une fois la machine et l’agent configurés, copiez la commande de connexion depuis votre espace de travail et exécutez-la sur cette machine.",
    sample: "Exemples de commandes",
    copy: "Copier les commandes",
    copied: "Copié",
    failed: "La copie a échoué. Sélectionnez les commandes pour les copier.",
  },
  deploy: {
    title:
      "L’espace de travail dans le cloud. L’exécution et les clés sous votre contrôle.",
    text: "Gardez l’équipe et les agents sur la même longueur d’onde. Vous choisissez où ils tournent et à quels outils ils accèdent.",
    workspace: "Espace de travail OwlSpace",
    soon: "Recommandé · Bientôt disponible",
    connections: [
      {
        title: "Vos machines",
        text: "Le code, les fichiers locaux et les clés d’exécution restent sur votre ordinateur ou votre serveur jusqu’à ce que vous les partagiez.",
      },
      {
        title: "Vos comptes d’agents cloud",
        text: "Votre fournisseur exécute l’agent. OwlSpace chiffre au repos la clé d’API de la connexion.",
      },
      {
        title: "Les outils de votre équipe",
        text: "Connectez les outils via OAuth et donnez accès à ceux dont la tâche a besoin.",
      },
    ],
    trust: [
      "Exécution locale sur vos machines",
      "Clés des connexions cloud chiffrées au repos",
      "Accès aux outils selon les droits accordés",
      "Zéro télémétrie dans la version open source",
    ],
    cloud: {
      title: "OwlSpace Cloud",
      text: "Démarrez avec un espace partagé gratuit et le coordinateur @Space intégré. Connectez vos agents locaux et cloud sans administrer de serveur.",
    },
    self: {
      title: "Auto-hébergement open source",
      text: "Exécutez le même moteur open source sur votre infrastructure, avec le binaire du serveur ou Docker Compose. La version open source n’envoie aucune télémétrie.",
    },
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
        question: "Quand OwlSpace Cloud sera-t-il disponible ?",
        answer:
          "OwlSpace Cloud arrive bientôt avec une offre gratuite pour démarrer. Vous pouvez déjà héberger la version open source sur votre infrastructure.",
      },
    ],
  },
  footer: {
    privacy: "Politique de confidentialité",
    terms: "Conditions d’utilisation",
    about: "À propos",
    contact: "Contact",
  },
  finale: {
    title: "Un seul endroit pour travailler avec votre équipe et ses agents.",
  },
};
