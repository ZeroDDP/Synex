// Объявляем модули. Каждый файл в src/ становится модулем.
pub mod docker;
pub mod errors;
pub mod git;
pub mod mon;
pub mod pty_ssh;
pub mod sftp;
mod shell;
pub mod ssh;
// Реэкспорт типов, чтобы из воркера было удобнее импортировать.
// Вместо `use synex_core::ssh::SshOutput` можно будет писать `use synex_core::SshOutput`.
pub use pty_ssh::{PtyEvent, PtyOptions, PtySession};
pub use ssh::SshOutput;
