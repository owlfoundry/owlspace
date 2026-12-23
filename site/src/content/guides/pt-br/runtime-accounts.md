---
title: Como gerenciar várias contas de agentes de programação
description: "Separe contas do Claude Code, Codex, OpenCode e outros agentes em várias máquinas. Escolha no OwlSpace qual conta cada agente pode usar."
tableLabel: "Login nativo, cadastro isolado e dados de uso por ambiente"
publishedDate: "2026-12-23"
---

Separe suas contas de trabalho das pessoais e defina qual delas cada agente pode usar na máquina em que roda. O OwlSpace pode seguir o login que já está ativo naquela máquina ou vincular o agente a uma conta isolada e verificada, cadastrada em um slot. As credenciais do provedor ficam na máquina.

## Por que os aliases do shell não bastam

Um alias que define `CLAUDE_CONFIG_DIR` ou `CODEX_HOME` funciona no seu terminal. O daemon, que roda em segundo plano, inicia o ambiente sem passar pelo alias. A máquina que pega o próximo cartão também pode ter caminhos e um login padrão diferentes. Cadastre um slot em cada máquina em que precisar da conta. Assim, o login, a verificação da conta e a execução usam a mesma origem local.

## Cadastre uma conta na máquina

Na máquina onde o agente vai rodar, habilite o gerenciamento de contas no perfil cadastrado. O recurso vem desativado. Se quiser continuar com o login nativo que já usa, não é preciso cadastrar um slot nem entrar de novo. O exemplo usa o perfil `work` e o [Codex](/pt-br/agents/codex/). Para os outros ambientes, use o valor de `--provider` indicado na tabela.

```bash
owlspace daemon runtime-accounts --profile work enable
owlspace daemon runtime-accounts --profile work prepare --provider codex
```

Copie para `slot` o `slot_id` que o comando `prepare` retornou. Entre na conta que quer separar, confirme o cadastro e dê um nome ao slot. Para o MiniMax Code, acrescente `--region cn` ou `--region global` ao comando `login`. No Kimi Code e no Qwen Code, use `/login` ou `/auth` no console nativo e saia dele antes de confirmar o cadastro.

```bash
slot='paste-slot-id-here'
owlspace daemon runtime-accounts --profile work login --slot "$slot"
owlspace daemon runtime-accounts --profile work register --slot "$slot"
owlspace daemon runtime-accounts --profile work label --slot "$slot" --name 'Work'
```

O cadastro verifica o vínculo e disponibiliza o slot para quem é dono da máquina, mesmo sem dados de uso. Escolha um nome curto, sem e-mail. Para Codex e Kimi Code, o dono da máquina com permissão de escrita em um workspace conectado também pode iniciar a autenticação por código de dispositivo no navegador. Termine na página oficial do provedor; o daemon verifica o novo slot antes de disponibilizá-lo. Os demais fluxos de login compatíveis rodam na própria máquina.

## Escolha ou troque a conta do agente

Como dono da máquina, com permissão de escrita no workspace do agente, salve uma destas opções nas configurações de conta do agente:

- **Seguir o login da máquina** (na interface, **Follow this machine**; valor `native_default`): usa o login nativo atual. Se você mudar esse login fora do OwlSpace, as novas tarefas podem usar a nova conta.
- **Contas isoladas** (`managed`): restringe o agente aos slots que você autorizou. Escolha qual deles deve ser usado. Sem uma seleção verificável, o OwlSpace bloqueia novas tarefas. Ele não volta para o login nativo nem troca de slot automaticamente se a cota acabar.

A troca vale só para novas tarefas. A execução que já foi autorizada continua vinculada à escolha e à geração da conta registradas no início. Para substituir uma conta, cadastre outro slot, autorize-o e selecione-o para o agente. Ao remover um slot antigo, os arquivos nativos continuam no disco.

```bash
owlspace daemon runtime-accounts --profile work unregister --slot "$slot"
```

## Quais ambientes permitem isolar contas?

Detectar o login nativo significa verificar a sessão que a máquina já usa. Cadastrar um slot significa verificar uma conta separada, que o agente poderá usar. A cota só aparece quando o OwlSpace consegue ligar o dado do provedor à conta que o agente realmente usa. Login desconhecido ou cota indisponível não significa que a conta saiu da sessão.

| Ambiente (`--provider`)       | Detecção do login nativo                                                            | Slot isolado                                                                                                                                                                              | Uso atribuível à conta                                                                                                     |
| ----------------------------- | ----------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------- |
| Codex (`codex`)               | `login status` informa o login do ChatGPT.                                          | `CODEX_HOME` com credenciais em arquivo. Uma nova instância do app-server verifica a conta do ChatGPT.                                                                                    | Cotas por período e créditos com limite.                                                                                   |
| Claude Code (`claude`)        | `auth status` confirma o login local do Claude.ai.                                  | `CLAUDE_CONFIG_DIR` por conta, com login Claude.ai e fluxo sem interface interativa verificados. Console sem chave, chaves de API e PTY interativo ficam de fora.                         | Limites da assinatura oficial quando disponíveis durante uma execução compatível sem interface interativa.                 |
| Kimi Code (`kimi-code`)       | O `/auth` nativo da Web confirma a conta gerenciada padrão.                         | `KIMI_CODE_HOME` privativo, com verificação da conta e da rota de modelo gerenciada.                                                                                                      | Cotas do plano por período e saldo de boosters quando disponíveis.                                                         |
| Qwen Code (`qwen-code`)       | Desconhecido antes de executar uma tarefa.                                          | `QWEN_HOME` privativo para Qwen Account with Subscription. Exige uma versão com dados da conta assinante via `qwen serve` e a rota ACP `qwen-subscription`.                               | Eventos de esgotamento e renovação da cota na rota ACP nativa padrão. O slot isolado pode ser cadastrado sem dados de uso. |
| MiniMax Code (`minimax-code`) | Desconhecido.                                                                       | OAuth do MiniMax Cloud em um perfil isolado (`--region cn` ou `--region global`). Uma troca de geração do OAuth, inclusive após renovar a sessão, exige um novo slot e outra autorização. | Sem cota de assinatura atribuível. `/usage` mostra o uso da sessão.                                                        |
| Grok Build (`grok-build`)     | Uso nativo ou indicação explícita de que não há login na rota padrão compatível.    | Cadastro local no Unix, com `GROK_HOME` e socket de liderança privativos na rota `grok-build-plan`.                                                                                       | Cota e créditos do plano nativo quando o provedor os informa.                                                              |
| OpenCode (`opencode`)         | Desconhecido antes da execução; requer evidências do caminho ACP e da conta em uso. | Servidor privativo e `OPENCODE_DB`, com exatamente uma credencial OAuth do OpenCode na rota `opencode-go`. Servidores externos ou personalizados ficam de fora.                           | Limites do OpenCode Go em janela móvel, semana e mês. Gastos no Console não identificam a conta.                           |

### Dados de uso sem seleção de conta isolada

Estes ambientes seguem o login nativo da máquina. Eles podem informar o uso quando a rota compatível fornece evidências da conta e da cota:

- **Antigravity:** confirma pela leitura de uso nativa ou pela indicação explícita de que não há login; `agy usage --json` informa limites por grupo de modelos.
- **GitHub Copilot:** confirma pela leitura de uso nativa ou pela indicação explícita de que não há login; o SDK traz cotas finitas do plano. O uso com chave própria (BYOK) fica de fora.
- **Kiro:** confirma pela leitura de uso nativa ou pela indicação explícita de que não há login; informa limites do plano e dos adicionais ativos. Excedente não conta como saldo.
- **Qoder:** confirma pela leitura de uso nativa ou pela indicação explícita de que não há login; informa as cotas verificadas da assinatura oficial e dos adicionais.
- **Trae:** login desconhecido antes de executar a tarefa. Informa a cota pessoal ou do Agent Plan para funcionários quando o app-server auxiliar confirma a rota ACP compatível.

## O que fica privado

As credenciais do provedor ficam no armazenamento local do ambiente. O PostgreSQL guarda dados de coordenação: cadastros dos slots e sua ordem, revisões da configuração, a conta fixada para cada execução e as informações de uso recebidas. As credenciais locais não são enviadas ao PostgreSQL.

Só o dono da máquina pode ver o diretório de contas da máquina, a configuração de conta do agente e o ID do último slot verificado. Ao compartilhar o uso com o workspace (**Share usage with the workspace**, `share_runtime_usage`), quem pode ver o agente também pode consultar o resumo de uso. O resumo não inclui ID, nome, e-mail nem identificador externo da conta e não concede permissão para disparar trabalho. Os donos do agente e da máquina continuam vendo o uso mesmo com o compartilhamento desativado.

Consulte as especificações de [compatibilidade por ambiente](https://github.com/owlfoundry/owlspace/blob/main/spec/cli/harness-playbooks.md#runtime-account-support), [comandos e perfis locais](https://github.com/owlfoundry/owlspace/blob/main/spec/cli/profiles-and-daemon.md#runtime-account-management), [seleção de conta e uso](https://github.com/owlfoundry/owlspace/blob/main/spec/07-daemon-and-agent-integrations.md#runtime-accounts-and-usage) e [permissões de acesso](https://github.com/owlfoundry/owlspace/blob/main/spec/03-identity-permissions-and-privacy.md#runtime-account-authority).
