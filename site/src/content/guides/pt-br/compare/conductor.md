---
title: OwlSpace, Conductor e Paradev lado a lado
description: "Compare os sandboxes do Conductor, as branches paralelas do Paradev e a hospedagem própria do OwlSpace, com agentes locais e etapas de decisão."
tableLabel: "Comparativo de implantação do Conductor, Paradev e OwlSpace"
publishedDate: "2026-12-18"
---

## Ambientes prontos ou branches sob seu controle?

O [Conductor](https://www.conductor.build/) dá destaque a sandboxes na nuvem para equipes de agentes. Você pode usar suas assinaturas ou chaves e acompanhar o trabalho pelo desktop, celular ou API. A página remete ao [anúncio sobre a entrada na Meta](https://www.conductor.build/announcement). Existem workspaces locais, mas o [serviço de equipe na nuvem](https://www.conductor.build/terms) é proprietário.

O [Paradev](https://paradev.com/), antes Superset (`superset.sh`), tem código aberto sob licença MIT. Ele separa sessões em branches e oferece revisão de diffs e verificações de PR. Dá para usar a interface desktop, web ou móvel e executar agentes localmente ou na nuvem.

## Onde fica a coordenação

|                     | Conductor                            | Paradev                                        | OwlSpace                                                                  |
| ------------------- | ------------------------------------ | ---------------------------------------------- | ------------------------------------------------------------------------- |
| Ponto de partida    | Sandboxes de programação na nuvem    | Branches paralelas e revisão integrada         | Quadro compartilhado para pessoas e agentes                               |
| Escolha do ambiente | Assinaturas ou chaves do provedor    | Agentes existentes, na sua máquina ou na nuvem | Agentes nas máquinas cadastradas ou em provedores de nuvem compatíveis    |
| Hospedagem          | Serviço gerenciado com apps clientes | Código MIT; hospedagem própria ou nuvem        | Servidor em Rust com PostgreSQL 17 para hospedar; OwlSpace Cloud em breve |
| Organização         | Mudanças em paralelo                 | Sessões por branch, diffs e verificações de PR | Dependências entre cartões, Decision Gates e Remote MCP                   |

O servidor AGPLv3 do OwlSpace guarda o quadro, as permissões e o estado do fluxo. O CLI e o cliente têm licença BSD 3-Clause. Você traz seu próprio agente (BYOA): quando a execução é local, o runtime roda com o usuário do sistema operacional e segue suas próprias regras de acesso e aprovação. Um Decision Gate serve para pedir uma decisão sobre o trabalho. Já o servidor Remote MCP permite que clientes autorizados acessem cartões, discussões e arquivos.

## Quando optar por Conductor ou Paradev

**Conductor:** se o gargalo é preparar ambientes de execução a cada tarefa, vale começar por um sandbox hospedado. **Paradev:** se o problema é administrar várias branches e revisar mudanças sem perder o fio ao trocar de dispositivo, vale testar a opção MIT com execução local.

## Quando optar pelo OwlSpace

Use o OwlSpace quando aprovar, empacotar e validar são partes diferentes de uma entrega e precisam acontecer na ordem certa, em máquinas que você opera. Veja um exemplo no [guia de Codex CLI](/pt-br/agents/codex/) ou volte para o [comparativo de workspaces](/pt-br/compare/).
