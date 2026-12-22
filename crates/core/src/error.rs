use crate::model::{ProjectId, TagId, TaskId};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DomainError {
    #[error("Tarefa {0} já concluída.")]
    AlreadyDone(TaskId),
    #[error("Tarefa {0} está em andamento com {1}.")]
    Claimed(TaskId, String),
    #[error("Assuma a tarefa {0} antes de alterar o bloqueio.")]
    NotClaimed(TaskId),
    #[error("Informe o motivo do bloqueio.")]
    EmptyReason,
    #[error("O título não pode ficar vazio.")]
    EmptyTitle,
    #[error("O nome não pode ficar vazio.")]
    EmptyName,
    #[error("Projeto {0} não existe.")]
    ProjectNotFound(ProjectId),
    #[error("Tarefa {0} não existe.")]
    TaskNotFound(TaskId),
    #[error("Tag {0} não existe.")]
    TagNotFound(TagId),
    #[error("Já existe uma tag com esse nome neste projeto.")]
    DuplicateTag,
    #[error("A tag pertence a outro projeto.")]
    TagProjectMismatch,
}
