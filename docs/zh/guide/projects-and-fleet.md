---
description: 为各本地 Agent 选择工作文件夹、同步所选目录，并管理已注册的机器和配置档。
---

# Agent 文件夹与机器

工作文件夹决定本地 Agent 在哪里运行。每个 Agent 都在自己所属的机器上单独保存一份选择，用于卡片、频道、Agent 私信和自动化。

## 为 Agent 选择工作文件夹

1. 在**组织设置 → 机器**中将机器关联到工作区。机器所有者可以在[接入 Agent](./getting-started.md)时选目录，也可以稍后打开 Agent 的**工作文件夹**设置。
2. 从机器发现的目录中选择。如果运行通道支持多目录，也可以一次添加某组建议中的全部目录。在机器上运行 `owlspace folder list` 查看当前发现的目录；用 `owlspace folder add DIRECTORY` 和 `owlspace folder remove DIRECTORY` 管理手动添加的清单项，不会删除本地文件。
3. 保存后，新任务使用新的选择，正在运行的任务继续使用原来的目录。选择**将文件夹同步给其他 Agent**，勾选要同步的目录和同一工作区、同一机器上的兼容 Agent。同步仅替换目标 Agent 的选择，不会复制文件，也不会联动后续改动。

没有选择目录时，Agent 在私有的内置工作目录中运行。选择一个目录时，Agent 直接在该目录中启动。选择多个时，Agent 在内置工作目录中启动，由运行环境打开所有选中的附加目录。切换选择不会清除内置工作目录的内容。

只有机器所有者能看到本机目录路径。已选路径消失后会标为不可用，可刷新清单、重新选择或移除。Agent 无法打开任一选中目录时会拒绝该任务；修复选择后再重试。

## 管理机器和配置档

在组织设置中打开**机器**，可以查看每台机器关联了哪些工作区。打开 **Agent**，可以查看当前工作区的 Agent。设置回执显示就绪，表示该步骤已完成。分派任务前，请再确认运行环境可用。若连接请求在守护进程认领前过期，重新为同一个 Agent 发起连接即可。

跨组织工作时，用 `owlspace profile list` 查看配置档，用 `owlspace profile use PROFILE` 选择默认配置档。同一用户的守护进程可同时管理多个已注册的配置档。

## 恢复或移除机器

如果机器仍在使用，但凭据已被撤销，请为这台机器签发恢复码，再运行 `owlspace enroll ORIGIN --profile PROFILE --recover-enrollment`。这条命令会更换原机器的凭据。若 Agent 凭据也已丢失，请另行配置。详见[配置档与守护进程](https://github.com/owlfoundry/owlspace/blob/main/spec/cli/profiles-and-daemon.md#enrollment-and-repair)。

要永久移除机器，在组织设置中选择**删除机器**。这会撤销访问并移除工作区关联，删除后不能恢复。如果还要停用本地守护进程，用 `owlspace daemon uninstall` 移除服务注册，或按 [CLI 卸载指南](./cli.md)移除程序，并按需清理本地数据。
