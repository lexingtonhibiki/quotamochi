use std::{
    fmt::{self, Write as _},
    future::Future,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

use quota_core::config::Language;
use reqwest::{header, Client, Response, StatusCode, Url};
use tokio::{
    fs::{self, File},
    io::{AsyncReadExt, AsyncWriteExt},
};

use crate::http;

const GITHUB: &str = "https://github.com/";
const USER_AGENT: &str = "QuotaMochi";
const INSTALLER_PREFIX: &str = "QuotaMochi-";
const INSTALLER_SUFFIX: &str = "-windows-x86_64-setup.exe";
const MAX_REDIRECTS: usize = 5;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(180);
const PROGRESS_INTERVAL: Duration = Duration::from_millis(80);
const CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(50);
const MAX_CHECKSUM_BYTES: usize = 64 * 1024;
const MAX_INSTALLER_BYTES: u64 = 64 * 1024 * 1024;

const ALLOWED_DOWNLOAD_HOSTS: &[&str] = &[
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
    "github-releases.githubusercontent.com",
];

const SHA256_INIT: [u32; 8] = [
    0x6a09_e667, 0xbb67_ae85, 0x3c6e_f372, 0xa54f_f53a,
    0x510e_527f, 0x9b05_688c, 0x1f83_d9ab, 0x5be0_cd19,
];

const SHA256_K: [u32; 64] = [
    0x428a_2f98, 0x7137_4491, 0xb5c0_fbcf, 0xe9b5_dba5,
    0x3956_c25b, 0x59f1_11f1, 0x923f_82a4, 0xab1c_5ed5,
    0xd807_aa98, 0x1283_5b01, 0x2431_85be, 0x550c_7dc3,
    0x72be_5d74, 0x80de_b1fe, 0x9bdc_06a7, 0xc19b_f174,
    0xe49b_69c1, 0xefbe_4786, 0x0fc1_9dc6, 0x240c_a1cc,
    0x2de9_2c6f, 0x4a74_84aa, 0x5cb0_a9dc, 0x76f9_88da,
    0x983e_5152, 0xa831_c66d, 0xb003_27c8, 0xbf59_7fc7,
    0xc6e0_0bf3, 0xd5a7_9147, 0x06ca_6351, 0x1429_2967,
    0x27b7_0a85, 0x2e1b_2138, 0x4d2c_6dfc, 0x5338_0d13,
    0x650a_7354, 0x766a_0abb, 0x81c2_c92e, 0x9272_2c85,
    0xa2bf_e8a1, 0xa81a_664b, 0xc24b_8b70, 0xc76c_51a3,
    0xd192_e819, 0xd699_0624, 0xf40e_3585, 0x106a_a070,
    0x19a4_c116, 0x1e37_6c08, 0x2748_774c, 0x34b0_bcb5,
    0x391c_0cb3, 0x4ed8_aa4a, 0x5b9c_ca4f, 0x682e_6ff3,
    0x748f_82ee, 0x78a5_636f, 0x84c8_7814, 0x8cc7_0208,
    0x90be_fffa, 0xa450_6ceb, 0xbef9_a3f7, 0xc671_78f2,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    pub url: String,
    pub update_available: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadEvent {
    Progress { downloaded: u64, total: Option<u64> },
    Verifying,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckError {
    InvalidRepository,
    ClientInit,
    Network,
    NotFound,
    RateLimited,
    UpstreamUnavailable,
    NoPublicRelease,
    InvalidRemoteTag,
    InvalidCurrentVersion,
}

impl CheckError {
    pub fn message_lang(&self, lang: Language) -> &'static str {
        match (self, lang) {
            (Self::InvalidRepository, Language::ZhCn) => "请输入有效的 GitHub 仓库。",
            (Self::InvalidRepository, Language::ZhTw) => "請輸入有效的 GitHub 儲存庫。",
            (Self::InvalidRepository, Language::En) => "Enter a valid GitHub repository.",
            (Self::InvalidRepository, Language::Ja) => "有効な GitHub リポジトリを入力してください。",
            (Self::InvalidRepository, Language::Ko) => "올바른 GitHub 저장소를 입력해 주세요.",
            (Self::InvalidRepository, Language::Ru) => "Введите корректный репозиторий GitHub.",
            (Self::InvalidRepository, Language::De) => "Bitte ein gültiges GitHub-Repository angeben.",
            (Self::InvalidRepository, Language::Fr) => "Veuillez saisir un dépôt GitHub valide.",
            (Self::InvalidRepository, Language::Es) => "Introduce un repositorio de GitHub válido.",
            (Self::InvalidRepository, Language::PtBr) => "Informe um repositório do GitHub válido.",

            (Self::ClientInit, Language::ZhCn) => "无法初始化更新检查。",
            (Self::ClientInit, Language::ZhTw) => "無法初始化更新檢查。",
            (Self::ClientInit, Language::En) => "Unable to initialize update check.",
            (Self::ClientInit, Language::Ja) => "更新チェックを初期化できませんでした。",
            (Self::ClientInit, Language::Ko) => "업데이트 확인을 초기화할 수 없습니다.",
            (Self::ClientInit, Language::Ru) => "Не удалось инициализировать проверку обновлений.",
            (Self::ClientInit, Language::De) => "Update-Prüfung konnte nicht initialisiert werden.",
            (Self::ClientInit, Language::Fr) => "Impossible d'initialiser la vérification des mises à jour.",
            (Self::ClientInit, Language::Es) => "No se pudo inicializar la comprobación de actualizaciones.",
            (Self::ClientInit, Language::PtBr) => "Não foi possível inicializar a verificação de atualizações.",

            (Self::Network, Language::ZhCn) => "无法连接 GitHub，请重试。",
            (Self::Network, Language::ZhTw) => "無法連線至 GitHub，請重試。",
            (Self::Network, Language::En) => "Unable to reach GitHub. Please retry.",
            (Self::Network, Language::Ja) => "GitHub に接続できませんでした。再試行してください。",
            (Self::Network, Language::Ko) => "GitHub에 연결할 수 없습니다. 다시 시도해 주세요.",
            (Self::Network, Language::Ru) => "Не удалось подключиться к GitHub. Повторите попытку.",
            (Self::Network, Language::De) => "Verbindung zu GitHub fehlgeschlagen. Bitte erneut versuchen.",
            (Self::Network, Language::Fr) => "Impossible de joindre GitHub. Veuillez réessayer.",
            (Self::Network, Language::Es) => "No se pudo conectar con GitHub. Inténtalo de nuevo.",
            (Self::Network, Language::PtBr) => "Não foi possível conectar ao GitHub. Tente novamente.",

            (Self::NotFound, Language::ZhCn) => "这个仓库没有公开的正式版本。",
            (Self::NotFound, Language::ZhTw) => "這個儲存庫沒有公開的正式版本。",
            (Self::NotFound, Language::En) => "This repository has no public release.",
            (Self::NotFound, Language::Ja) => "このリポジトリには公開リリースがありません。",
            (Self::NotFound, Language::Ko) => "이 저장소에 공개된 정식 릴리스가 없습니다.",
            (Self::NotFound, Language::Ru) => "У этого репозитория нет публичных релизов.",
            (Self::NotFound, Language::De) => "Dieses Repository hat kein öffentliches Release.",
            (Self::NotFound, Language::Fr) => "Ce dépôt n'a aucune version publique.",
            (Self::NotFound, Language::Es) => "Este repositorio no tiene lanzamientos públicos.",
            (Self::NotFound, Language::PtBr) => "Este repositório não possui lançamentos públicos.",

            (Self::RateLimited, Language::ZhCn) => "GitHub 暂时限制了查询次数，请稍后再试。",
            (Self::RateLimited, Language::ZhTw) => "GitHub 暫時限制了查詢次數，請稍後再試。",
            (Self::RateLimited, Language::En) => {
                "GitHub temporarily rate-limited update checks. Try again later."
            }
            (Self::RateLimited, Language::Ja) => {
                "GitHub のリクエスト制限に達しました。しばらくしてから再試行してください。"
            }
            (Self::RateLimited, Language::Ko) => {
                "GitHub 요청 횟수가 일시적으로 제한되었습니다. 잠시 후 다시 시도해 주세요."
            }
            (Self::RateLimited, Language::Ru) => {
                "GitHub временно ограничил частоту запросов. Попробуйте позже."
            }
            (Self::RateLimited, Language::De) => {
                "GitHub hat Anfragen vorübergehend begrenzt. Bitte später erneut versuchen."
            }
            (Self::RateLimited, Language::Fr) => {
                "GitHub a temporairement limité les requêtes. Réessayez plus tard."
            }
            (Self::RateLimited, Language::Es) => {
                "GitHub limitó temporalmente las consultas. Inténtalo más tarde."
            }
            (Self::RateLimited, Language::PtBr) => {
                "O GitHub limitou temporariamente as consultas. Tente novamente mais tarde."
            }

            (Self::UpstreamUnavailable, Language::ZhCn) => "GitHub 暂时无法提供版本信息。",
            (Self::UpstreamUnavailable, Language::ZhTw) => "GitHub 暫時無法提供版本資訊。",
            (Self::UpstreamUnavailable, Language::En) => {
                "GitHub is temporarily unable to provide release info."
            }
            (Self::UpstreamUnavailable, Language::Ja) => {
                "GitHub からリリース情報を取得できませんでした。"
            }
            (Self::UpstreamUnavailable, Language::Ko) => {
                "GitHub에서 일시적으로 버전 정보를 제공할 수 없습니다."
            }
            (Self::UpstreamUnavailable, Language::Ru) => {
                "GitHub временно не может предоставить информацию о версии."
            }
            (Self::UpstreamUnavailable, Language::De) => {
                "GitHub kann derzeit keine Versionsinformationen bereitstellen."
            }
            (Self::UpstreamUnavailable, Language::Fr) => {
                "GitHub ne peut pas fournir les informations de version pour le moment."
            }
            (Self::UpstreamUnavailable, Language::Es) => {
                "GitHub no puede proporcionar información de la versión en este momento."
            }
            (Self::UpstreamUnavailable, Language::PtBr) => {
                "O GitHub não consegue fornecer informações de versão no momento."
            }

            (Self::NoPublicRelease, Language::ZhCn) => "未找到这个仓库的公开正式发行版。",
            (Self::NoPublicRelease, Language::ZhTw) => "找不到這個儲存庫的公開正式發行版。",
            (Self::NoPublicRelease, Language::En) => {
                "No public release was found for this repository."
            }
            (Self::NoPublicRelease, Language::Ja) => {
                "このリポジトリの公開リリースが見つかりませんでした。"
            }
            (Self::NoPublicRelease, Language::Ko) => {
                "이 저장소의 공개 정식 릴리스를 찾을 수 없습니다."
            }
            (Self::NoPublicRelease, Language::Ru) => {
                "Публичный релиз для этого репозитория не найден."
            }
            (Self::NoPublicRelease, Language::De) => {
                "Für dieses Repository wurde kein öffentliches Release gefunden."
            }
            (Self::NoPublicRelease, Language::Fr) => {
                "Aucune version publique trouvée pour ce dépôt."
            }
            (Self::NoPublicRelease, Language::Es) => {
                "No se encontró ningún lanzamiento público para este repositorio."
            }
            (Self::NoPublicRelease, Language::PtBr) => {
                "Nenhum lançamento público encontrado para este repositório."
            }

            (Self::InvalidRemoteTag, Language::ZhCn) => "发行版标签应使用 vX.Y.Z 格式。",
            (Self::InvalidRemoteTag, Language::ZhTw) => "發行版標籤應使用 vX.Y.Z 格式。",
            (Self::InvalidRemoteTag, Language::En) => "Release tag must use vX.Y.Z format.",
            (Self::InvalidRemoteTag, Language::Ja) => "リリースタグは vX.Y.Z 形式である必要があります。",
            (Self::InvalidRemoteTag, Language::Ko) => "릴리스 태그는 vX.Y.Z 형식이어야 합니다.",
            (Self::InvalidRemoteTag, Language::Ru) => "Тег релиза должен иметь формат vX.Y.Z.",
            (Self::InvalidRemoteTag, Language::De) => "Das Release-Tag muss das Format vX.Y.Z haben.",
            (Self::InvalidRemoteTag, Language::Fr) => "L'étiquette de version doit utiliser le format vX.Y.Z.",
            (Self::InvalidRemoteTag, Language::Es) => "La etiqueta de versión debe usar el formato vX.Y.Z.",
            (Self::InvalidRemoteTag, Language::PtBr) => "A tag de lançamento deve usar o formato vX.Y.Z.",

            (Self::InvalidCurrentVersion, Language::ZhCn) => "无法识别当前应用版本。",
            (Self::InvalidCurrentVersion, Language::ZhTw) => "無法辨識目前應用程式版本。",
            (Self::InvalidCurrentVersion, Language::En) => {
                "Unable to identify the current application version."
            }
            (Self::InvalidCurrentVersion, Language::Ja) => {
                "現在のアプリバージョンを識別できません。"
            }
            (Self::InvalidCurrentVersion, Language::Ko) => {
                "현재 앱 버전을 확인할 수 없습니다."
            }
            (Self::InvalidCurrentVersion, Language::Ru) => {
                "Не удалось определить текущую версию приложения."
            }
            (Self::InvalidCurrentVersion, Language::De) => {
                "Die aktuelle Anwendungsversion konnte nicht erkannt werden."
            }
            (Self::InvalidCurrentVersion, Language::Fr) => {
                "Impossible d'identifier la version actuelle de l'application."
            }
            (Self::InvalidCurrentVersion, Language::Es) => {
                "No se pudo identificar la versión actual de la aplicación."
            }
            (Self::InvalidCurrentVersion, Language::PtBr) => {
                "Não foi possível identificar a versão atual do aplicativo."
            }
        }
    }

    pub fn message(&self, english: bool) -> &'static str {
        self.message_lang(if english {
            Language::En
        } else {
            Language::ZhCn
        })
    }
}

impl fmt::Display for CheckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message_lang(Language::En))
    }
}

impl std::error::Error for CheckError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadError {
    InvalidTarget,
    Network,
    ChecksumUnavailable,
    ChecksumMismatch,
    TooLarge,
    Cancelled,
    Io,
}

impl DownloadError {
    pub fn message_lang(&self, lang: Language) -> &'static str {
        match (self, lang) {
            (Self::InvalidTarget, Language::ZhCn) => "发行版目标或版本标签无效。",
            (Self::InvalidTarget, Language::ZhTw) => "發行版目標或版本標籤無效。",
            (Self::InvalidTarget, Language::En) => "Invalid release target or version tag.",
            (Self::InvalidTarget, Language::Ja) => {
                "リリースの宛先またはバージョンタグが無効です。"
            }
            (Self::InvalidTarget, Language::Ko) => {
                "릴리스 대상 또는 버전 태그가 올바르지 않습니다."
            }
            (Self::InvalidTarget, Language::Ru) => "Недопустимая цель релиза или тег версии.",
            (Self::InvalidTarget, Language::De) => {
                "Ungültiges Release-Ziel oder ungültiges Versions-Tag."
            }
            (Self::InvalidTarget, Language::Fr) => {
                "Cible de version ou étiquette de version invalide."
            }
            (Self::InvalidTarget, Language::Es) => {
                "Destino de lanzamiento o etiqueta de versión no válidos."
            }
            (Self::InvalidTarget, Language::PtBr) => {
                "Destino de lançamento ou tag de versão inválido."
            }

            (Self::Network, Language::ZhCn) => "无法从 GitHub 下载更新，请重试。",
            (Self::Network, Language::ZhTw) => "無法從 GitHub 下載更新，請重試。",
            (Self::Network, Language::En) => {
                "Unable to download update from GitHub. Please retry."
            }
            (Self::Network, Language::Ja) => {
                "GitHub から更新をダウンロードできませんでした。再試行してください。"
            }
            (Self::Network, Language::Ko) => {
                "GitHub에서 업데이트를 다운로드할 수 없습니다. 다시 시도해 주세요."
            }
            (Self::Network, Language::Ru) => {
                "Не удалось загрузить обновление с GitHub. Повторите попытку."
            }
            (Self::Network, Language::De) => {
                "Update konnte nicht von GitHub heruntergeladen werden. Bitte erneut versuchen."
            }
            (Self::Network, Language::Fr) => {
                "Impossible de télécharger la mise à jour depuis GitHub. Veuillez réessayer."
            }
            (Self::Network, Language::Es) => {
                "No se pudo descargar la actualización desde GitHub. Inténtalo de nuevo."
            }
            (Self::Network, Language::PtBr) => {
                "Não foi possível baixar a atualização do GitHub. Tente novamente."
            }

            (Self::ChecksumUnavailable, Language::ZhCn) => {
                "无法获取发行版校验文件，已中止下载。"
            }
            (Self::ChecksumUnavailable, Language::ZhTw) => {
                "無法取得發行版校驗檔案，已中止下載。"
            }
            (Self::ChecksumUnavailable, Language::En) => {
                "Release checksum file is unavailable; download aborted."
            }
            (Self::ChecksumUnavailable, Language::Ja) => {
                "リリースのチェックサムファイルを取得できないため、ダウンロードを中止しました。"
            }
            (Self::ChecksumUnavailable, Language::Ko) => {
                "릴리스 체크섬 파일을 가져올 수 없어 다운로드를 중단했습니다."
            }
            (Self::ChecksumUnavailable, Language::Ru) => {
                "Файл контрольных сумм релиза недоступен; загрузка прервана."
            }
            (Self::ChecksumUnavailable, Language::De) => {
                "Prüfsummendatei des Releases ist nicht verfügbar; Download abgebrochen."
            }
            (Self::ChecksumUnavailable, Language::Fr) => {
                "Fichier de somme de contrôle indisponible ; téléchargement annulé."
            }
            (Self::ChecksumUnavailable, Language::Es) => {
                "El archivo de suma de verificación no está disponible; descarga cancelada."
            }
            (Self::ChecksumUnavailable, Language::PtBr) => {
                "Arquivo de soma de verificação indisponível; download cancelado."
            }

            (Self::ChecksumMismatch, Language::ZhCn) => {
                "安装包 SHA-256 校验失败，已删除文件。"
            }
            (Self::ChecksumMismatch, Language::ZhTw) => {
                "安裝檔 SHA-256 校驗失敗，已刪除檔案。"
            }
            (Self::ChecksumMismatch, Language::En) => {
                "Installer SHA-256 verification failed; file removed."
            }
            (Self::ChecksumMismatch, Language::Ja) => {
                "インストーラーの SHA-256 検証に失敗したため、ファイルを削除しました。"
            }
            (Self::ChecksumMismatch, Language::Ko) => {
                "설치 파일의 SHA-256 검증에 실패하여 파일을 삭제했습니다."
            }
            (Self::ChecksumMismatch, Language::Ru) => {
                "Проверка SHA-256 установщика не пройдена; файл удалён."
            }
            (Self::ChecksumMismatch, Language::De) => {
                "SHA-256-Prüfung des Installers fehlgeschlagen; Datei wurde entfernt."
            }
            (Self::ChecksumMismatch, Language::Fr) => {
                "La vérification SHA-256 du programme d'installation a échoué ; fichier supprimé."
            }
            (Self::ChecksumMismatch, Language::Es) => {
                "Falló la verificación SHA-256 del instalador; archivo eliminado."
            }
            (Self::ChecksumMismatch, Language::PtBr) => {
                "Falha na verificação SHA-256 do instalador; arquivo removido."
            }

            (Self::TooLarge, Language::ZhCn) => "安装包大小超出安全限制。",
            (Self::TooLarge, Language::ZhTw) => "安裝檔大小超出安全限制。",
            (Self::TooLarge, Language::En) => "Installer exceeds the maximum allowed size.",
            (Self::TooLarge, Language::Ja) => {
                "インストーラーのサイズが許容上限を超えています。"
            }
            (Self::TooLarge, Language::Ko) => {
                "설치 파일 크기가 허용된 최대 한도를 초과했습니다."
            }
            (Self::TooLarge, Language::Ru) => {
                "Размер установщика превышает максимально допустимый."
            }
            (Self::TooLarge, Language::De) => {
                "Der Installer überschreitet die maximal zulässige Größe."
            }
            (Self::TooLarge, Language::Fr) => {
                "Le programme d'installation dépasse la taille maximale autorisée."
            }
            (Self::TooLarge, Language::Es) => "El instalador supera el tamaño máximo permitido.",
            (Self::TooLarge, Language::PtBr) => "O instalador excede o tamanho máximo permitido.",

            (Self::Cancelled, Language::ZhCn) => "已取消更新下载。",
            (Self::Cancelled, Language::ZhTw) => "已取消更新下載。",
            (Self::Cancelled, Language::En) => "Update download cancelled.",
            (Self::Cancelled, Language::Ja) => "更新のダウンロードをキャンセルしました。",
            (Self::Cancelled, Language::Ko) => "업데이트 다운로드가 취소되었습니다.",
            (Self::Cancelled, Language::Ru) => "Загрузка обновления отменена.",
            (Self::Cancelled, Language::De) => "Update-Download abgebrochen.",
            (Self::Cancelled, Language::Fr) => "Téléchargement de la mise à jour annulé.",
            (Self::Cancelled, Language::Es) => "Descarga de la actualización cancelada.",
            (Self::Cancelled, Language::PtBr) => "Download da atualização cancelado.",

            (Self::Io, Language::ZhCn) => "无法将安装包保存到磁盘。",
            (Self::Io, Language::ZhTw) => "無法將安裝檔儲存到磁碟。",
            (Self::Io, Language::En) => "Unable to save installer to disk.",
            (Self::Io, Language::Ja) => "インストーラーをディスクに保存できませんでした。",
            (Self::Io, Language::Ko) => "설치 파일을 디스크에 저장할 수 없습니다.",
            (Self::Io, Language::Ru) => "Не удалось сохранить установщик на диск.",
            (Self::Io, Language::De) => {
                "Installer konnte nicht auf der Festplatte gespeichert werden."
            }
            (Self::Io, Language::Fr) => {
                "Impossible d'enregistrer le programme d'installation sur le disque."
            }
            (Self::Io, Language::Es) => "No se pudo guardar el instalador en el disco.",
            (Self::Io, Language::PtBr) => "Não foi possível salvar o instalador no disco.",
        }
    }

    pub fn message(&self, english: bool) -> &'static str {
        self.message_lang(if english {
            Language::En
        } else {
            Language::ZhCn
        })
    }
}

impl fmt::Display for DownloadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message_lang(Language::En))
    }
}

impl std::error::Error for DownloadError {}

struct Sha256 {
    state: [u32; 8],
    buffer: [u8; 64],
    buffered: usize,
    total_len: u64,
}

impl Sha256 {
    fn new() -> Self {
        Self {
            state: SHA256_INIT,
            buffer: [0; 64],
            buffered: 0,
            total_len: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);
        if self.buffered > 0 {
            let take = (64 - self.buffered).min(data.len());
            self.buffer[self.buffered..self.buffered + take].copy_from_slice(&data[..take]);
            self.buffered += take;
            data = &data[take..];
            if self.buffered == 64 {
                let block = self.buffer;
                self.compress(&block);
                self.buffered = 0;
            }
        }
        let (blocks, rem) = data.as_chunks::<64>();
        for block in blocks {
            self.compress(block);
        }
        if !rem.is_empty() {
            self.buffer[..rem.len()].copy_from_slice(rem);
            self.buffered = rem.len();
        }
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        let (words, _) = block.as_chunks::<4>();
        for (slot, word) in w.iter_mut().take(16).zip(words) {
            *slot = u32::from_be_bytes(*word);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, val) in self.state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *slot = slot.wrapping_add(val);
        }
    }

    fn finalize_hex(mut self) -> String {
        let bit_len = self.total_len.wrapping_mul(8);
        self.buffer[self.buffered] = 0x80;
        self.buffered += 1;
        if self.buffered > 56 {
            self.buffer[self.buffered..64].fill(0);
            let block = self.buffer;
            self.compress(&block);
            self.buffered = 0;
        }
        self.buffer[self.buffered..56].fill(0);
        self.buffer[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.buffer;
        self.compress(&block);
        let mut hex = String::with_capacity(64);
        for word in self.state {
            let _ = write!(&mut hex, "{word:08x}");
        }
        hex
    }
}

pub fn repository(input: &str) -> Option<String> {
    let input = input.trim().trim_end_matches('/');
    let path = input.strip_prefix(GITHUB).unwrap_or(input);
    let mut parts = path.split('/');
    let owner = parts.next()?;
    let name = parts.next()?.trim_end_matches(".git");
    let valid = |value: &str| {
        !value.is_empty()
            && value.len() <= 100
            && value != "."
            && value != ".."
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    if !valid(owner) || !valid(name) || owner.contains(['.', '_']) {
        return None;
    }
    match (parts.next(), parts.next(), parts.next()) {
        (None, None, None) | (Some("releases"), None | Some("latest"), None) => {
            Some(format!("{owner}/{name}"))
        }
        _ => None,
    }
}

fn version(tag: &str) -> Option<[u64; 3]> {
    let mut pieces = tag.strip_prefix('v').unwrap_or(tag).split('.');
    let mut version = [0; 3];
    for part in &mut version {
        let text = pieces.next()?;
        if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *part = text.parse().ok()?;
    }
    pieces.next().is_none().then_some(version)
}

pub fn windows_installer_name(tag: &str) -> Option<String> {
    let ver = tag.strip_prefix('v')?;
    let [major, minor, patch] = version(tag)?;
    let canonical = format!("{major}.{minor}.{patch}");
    if ver != canonical {
        return None;
    }
    Some(format!("{INSTALLER_PREFIX}{canonical}{INSTALLER_SUFFIX}"))
}

pub fn parse_sha256sums(text: &str, filename: &str) -> Option<String> {
    if filename.is_empty() {
        return None;
    }
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut found: Option<String> = None;
    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        let trimmed = line.trim_start();
        let Some(ws_idx) = trimmed.find([' ', '\t']) else {
            continue;
        };
        let (hash, rest) = trimmed.split_at(ws_idx);
        if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let rest = rest.trim_start_matches([' ', '\t']);
        let name = rest.strip_prefix('*').unwrap_or(rest).trim_end();
        if name == filename {
            let normalized = hash.to_ascii_lowercase();
            if let Some(prev) = &found {
                if prev != &normalized {
                    return None;
                }
            } else {
                found = Some(normalized);
            }
        }
    }
    found
}

fn allowed_download_host(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url
            .host_str()
            .is_some_and(|host| ALLOWED_DOWNLOAD_HOSTS.contains(&host))
}

fn release_tag<'a>(repo: &str, location: &'a str) -> Option<&'a str> {
    let path = location
        .strip_prefix(GITHUB)
        .or_else(|| location.strip_prefix('/'))?;
    let (target, tag) = path.split_once("/releases/tag/")?;
    target.eq_ignore_ascii_case(repo).then_some(tag)
}

pub async fn latest_checked(repo: &str, current: &str) -> Result<Release, CheckError> {
    let repo = repository(repo).ok_or(CheckError::InvalidRepository)?;
    let url = format!("{GITHUB}{repo}/releases/latest");
    let client = http::client().map_err(|_| CheckError::ClientInit)?;
    let response = client
        .get(url)
        .header(header::USER_AGENT, USER_AGENT)
        .send()
        .await
        .map_err(|_| CheckError::Network)?;
    match response.status() {
        status if status.is_redirection() => {}
        StatusCode::NOT_FOUND => return Err(CheckError::NotFound),
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS => {
            return Err(CheckError::RateLimited);
        }
        _ => return Err(CheckError::UpstreamUnavailable),
    }
    let tag = response
        .headers()
        .get(header::LOCATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|location| release_tag(&repo, location))
        .ok_or(CheckError::NoPublicRelease)?;
    let remote = version(tag).ok_or(CheckError::InvalidRemoteTag)?;
    let local = version(current).ok_or(CheckError::InvalidCurrentVersion)?;
    Ok(Release {
        url: format!("{GITHUB}{repo}/releases/tag/{tag}"),
        tag: tag.to_owned(),
        update_available: remote > local,
    })
}

pub async fn latest(repo: &str, current: &str) -> Result<Release, &'static str> {
    latest_checked(repo, current)
        .await
        .map_err(|err| err.message_lang(Language::ZhCn))
}

pub async fn download_windows_installer(
    repo: &str,
    tag: &str,
    dest_dir: &Path,
    cancel: Arc<AtomicBool>,
    on_progress: impl Fn(u64, Option<u64>) + Send + Sync,
) -> Result<PathBuf, DownloadError> {
    download_windows_installer_with_events(repo, tag, dest_dir, cancel, move |event| {
        if let DownloadEvent::Progress { downloaded, total } = event {
            on_progress(downloaded, total);
        }
    })
    .await
}

pub async fn download_windows_installer_with_events(
    repo: &str,
    tag: &str,
    dest_dir: &Path,
    cancel: Arc<AtomicBool>,
    on_event: impl Fn(DownloadEvent) + Send + Sync,
) -> Result<PathBuf, DownloadError> {
    let repo = repository(repo).ok_or(DownloadError::InvalidTarget)?;
    let filename = windows_installer_name(tag).ok_or(DownloadError::InvalidTarget)?;
    let checksums_url =
        Url::parse(&format!("{GITHUB}{repo}/releases/download/{tag}/SHA256SUMS.txt"))
            .map_err(|_| DownloadError::InvalidTarget)?;
    let installer_url = Url::parse(&format!("{GITHUB}{repo}/releases/download/{tag}/{filename}"))
        .map_err(|_| DownloadError::InvalidTarget)?;

    download_from_urls(
        checksums_url,
        installer_url,
        &filename,
        dest_dir,
        cancel,
        allowed_download_host,
        MAX_INSTALLER_BYTES,
        on_event,
    )
    .await
}

fn download_client(allow_host: fn(&Url) -> bool) -> Result<Client, DownloadError> {
    Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(DOWNLOAD_TIMEOUT)
        .timeout(DOWNLOAD_TIMEOUT)
        .redirect(reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() > MAX_REDIRECTS {
                attempt.error("too many redirects")
            } else if !allow_host(attempt.url()) {
                attempt.error("disallowed download host")
            } else {
                attempt.follow()
            }
        }))
        .build()
        .map_err(|_| DownloadError::Network)
}

async fn run_cancellable<T>(
    cancel: &AtomicBool,
    fut: impl Future<Output = T>,
) -> Result<T, DownloadError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(DownloadError::Cancelled);
    }
    tokio::pin!(fut);
    let mut ticker = tokio::time::interval(CANCEL_POLL_INTERVAL);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    ticker.tick().await;
    loop {
        tokio::select! {
            biased;
            res = &mut fut => {
                if cancel.load(Ordering::Relaxed) {
                    return Err(DownloadError::Cancelled);
                }
                return Ok(res);
            }
            _ = ticker.tick() => {
                if cancel.load(Ordering::Relaxed) {
                    return Err(DownloadError::Cancelled);
                }
            }
        }
    }
}

async fn fetch_expected_sha256(
    client: &Client,
    checksums_url: Url,
    filename: &str,
    cancel: &AtomicBool,
) -> Result<String, DownloadError> {
    let mut response = run_cancellable(
        cancel,
        client
            .get(checksums_url)
            .header(header::USER_AGENT, USER_AGENT)
            .send(),
    )
    .await?
    .map_err(|_| DownloadError::Network)?;

    match response.status() {
        status if status.is_success() => {}
        StatusCode::NOT_FOUND | StatusCode::GONE => return Err(DownloadError::ChecksumUnavailable),
        _ => return Err(DownloadError::Network),
    }

    if response
        .content_length()
        .is_some_and(|len| len > MAX_CHECKSUM_BYTES as u64)
    {
        return Err(DownloadError::ChecksumUnavailable);
    }

    let mut payload = Vec::new();
    loop {
        let chunk = run_cancellable(cancel, response.chunk())
            .await?
            .map_err(|_| DownloadError::Network)?;
        let Some(chunk) = chunk else {
            break;
        };
        if chunk.len() > MAX_CHECKSUM_BYTES.saturating_sub(payload.len()) {
            return Err(DownloadError::ChecksumUnavailable);
        }
        payload.extend_from_slice(&chunk);
    }

    let text = std::str::from_utf8(&payload).map_err(|_| DownloadError::ChecksumUnavailable)?;
    parse_sha256sums(text, filename).ok_or(DownloadError::ChecksumUnavailable)
}

async fn hash_regular_file(
    path: &Path,
    max_bytes: u64,
    cancel: &AtomicBool,
    on_event: &(impl Fn(DownloadEvent) + Send + Sync),
) -> Result<Option<(String, u64)>, DownloadError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(DownloadError::Cancelled);
    }
    let Ok(meta) = fs::symlink_metadata(path).await else {
        return Ok(None);
    };
    if !meta.file_type().is_file() || meta.len() > max_bytes {
        return Ok(None);
    }
    let Ok(mut file) = File::open(path).await else {
        return Ok(None);
    };
    on_event(DownloadEvent::Verifying);
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total: u64 = 0;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(DownloadError::Cancelled);
        }
        let Ok(read) = file.read(&mut buf).await else {
            return Ok(None);
        };
        if read == 0 {
            break;
        }
        total = total.saturating_add(read as u64);
        if total > max_bytes {
            return Ok(None);
        }
        hasher.update(&buf[..read]);
    }
    Ok(Some((hasher.finalize_hex(), total)))
}

async fn stream_installer_to_part(
    mut response: Response,
    file: &mut File,
    total: Option<u64>,
    max_bytes: u64,
    cancel: &AtomicBool,
    on_event: &(impl Fn(DownloadEvent) + Send + Sync),
) -> Result<Sha256, DownloadError> {
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    on_event(DownloadEvent::Progress { downloaded: 0, total });
    let mut last_emit = Instant::now();
    let mut last_reported: u64 = 0;

    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(DownloadError::Cancelled);
        }
        let chunk = run_cancellable(cancel, response.chunk())
            .await?
            .map_err(|_| DownloadError::Network)?;
        let Some(chunk) = chunk else {
            break;
        };
        if cancel.load(Ordering::Relaxed) {
            return Err(DownloadError::Cancelled);
        }
        if chunk.is_empty() {
            continue;
        }
        let next = downloaded
            .checked_add(chunk.len() as u64)
            .ok_or(DownloadError::TooLarge)?;
        if next > max_bytes {
            return Err(DownloadError::TooLarge);
        }
        hasher.update(&chunk);
        file.write_all(&chunk).await.map_err(|_| DownloadError::Io)?;
        downloaded = next;

        let now = Instant::now();
        if now.duration_since(last_emit) >= PROGRESS_INTERVAL {
            on_event(DownloadEvent::Progress { downloaded, total });
            last_emit = now;
            last_reported = downloaded;
        }
    }

    if cancel.load(Ordering::Relaxed) {
        return Err(DownloadError::Cancelled);
    }
    if downloaded != last_reported || total.is_none() {
        on_event(DownloadEvent::Progress {
            downloaded,
            total: total.or(Some(downloaded)),
        });
    }
    file.flush().await.map_err(|_| DownloadError::Io)?;
    file.sync_all().await.map_err(|_| DownloadError::Io)?;
    Ok(hasher)
}

async fn cleanup_stale_installers(dest_dir: &Path, keep_filename: &str) {
    let Ok(mut entries) = fs::read_dir(dest_dir).await else {
        return;
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name == keep_filename {
            continue;
        }
        let is_old_installer =
            name.starts_with(INSTALLER_PREFIX) && name.ends_with(INSTALLER_SUFFIX);
        let is_part = name.ends_with(".part");
        if (is_old_installer || is_part)
            && entry.file_type().await.is_ok_and(|ft| ft.is_file())
        {
            let _ = fs::remove_file(entry.path()).await;
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn download_from_urls(
    checksums_url: Url,
    installer_url: Url,
    filename: &str,
    dest_dir: &Path,
    cancel: Arc<AtomicBool>,
    allow_host: fn(&Url) -> bool,
    max_installer_bytes: u64,
    on_event: impl Fn(DownloadEvent) + Send + Sync,
) -> Result<PathBuf, DownloadError> {
    if !allow_host(&checksums_url) || !allow_host(&installer_url) {
        return Err(DownloadError::InvalidTarget);
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(DownloadError::Cancelled);
    }

    let client = download_client(allow_host)?;
    let expected_sha256 =
        fetch_expected_sha256(&client, checksums_url, filename, cancel.as_ref()).await?;

    fs::create_dir_all(dest_dir)
        .await
        .map_err(|_| DownloadError::Io)?;
    let final_path = dest_dir.join(filename);

    if let Some((existing_sha256, size)) =
        hash_regular_file(&final_path, max_installer_bytes, cancel.as_ref(), &on_event).await?
    {
        if existing_sha256 == expected_sha256 {
            on_event(DownloadEvent::Progress {
                downloaded: size,
                total: Some(size),
            });
            cleanup_stale_installers(dest_dir, filename).await;
            return Ok(final_path);
        }
    }

    let response = run_cancellable(
        cancel.as_ref(),
        client
            .get(installer_url)
            .header(header::USER_AGENT, USER_AGENT)
            .send(),
    )
    .await?
    .map_err(|_| DownloadError::Network)?;

    if !response.status().is_success() {
        return Err(DownloadError::Network);
    }

    let total = response.content_length();
    if total.is_some_and(|len| len > max_installer_bytes) {
        return Err(DownloadError::TooLarge);
    }

    let part_path = dest_dir.join(format!("{filename}.part"));
    if fs::symlink_metadata(&part_path).await.is_ok() {
        let _ = fs::remove_file(&part_path).await;
    }
    let mut file = File::create(&part_path)
        .await
        .map_err(|_| DownloadError::Io)?;
    let stream_result = stream_installer_to_part(
        response,
        &mut file,
        total,
        max_installer_bytes,
        cancel.as_ref(),
        &on_event,
    )
    .await;
    drop(file);

    let hasher = match stream_result {
        Ok(hasher) => hasher,
        Err(err) => {
            let _ = fs::remove_file(&part_path).await;
            return Err(err);
        }
    };

    on_event(DownloadEvent::Verifying);
    let actual_sha256 = hasher.finalize_hex();
    if actual_sha256 != expected_sha256 {
        let _ = fs::remove_file(&part_path).await;
        return Err(DownloadError::ChecksumMismatch);
    }
    if cancel.load(Ordering::Relaxed) {
        let _ = fs::remove_file(&part_path).await;
        return Err(DownloadError::Cancelled);
    }

    if fs::rename(&part_path, &final_path).await.is_err() {
        let _ = fs::remove_file(&final_path).await;
        if fs::rename(&part_path, &final_path).await.is_err() {
            let _ = fs::remove_file(&part_path).await;
            return Err(DownloadError::Io);
        }
    }

    cleanup_stale_installers(dest_dir, filename).await;
    Ok(final_path)
}

#[cfg(test)]
mod tests {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex,
    };

    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        sync::Notify,
    };

    use super::*;

    fn sha256_hex(data: &[u8]) -> String {
        let mut hasher = Sha256::new();
        hasher.update(data);
        hasher.finalize_hex()
    }

    fn allowed_loopback_test_host(url: &Url) -> bool {
        url.scheme() == "http"
            && url.username().is_empty()
            && url.password().is_none()
            && url.host_str() == Some("127.0.0.1")
    }

    #[derive(Clone)]
    enum MockReply {
        Bytes {
            status: &'static str,
            body: Vec<u8>,
            content_length: Option<u64>,
            chunks: Option<usize>,
        },
        Redirect {
            location: String,
        },
        StallAfterFirstChunk {
            first_chunk: Vec<u8>,
            total_len: u64,
            first_sent: Arc<Notify>,
            release: Arc<Notify>,
        },
    }

    async fn spawn_mock_server<F>(handler: F) -> (String, tokio::task::JoinHandle<()>)
    where
        F: Fn(&str) -> MockReply + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handler = Arc::new(handler);
        let task = tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let handler = Arc::clone(&handler);
                tokio::spawn(async move {
                    let mut req = Vec::new();
                    let mut buf = [0u8; 1024];
                    while !req.windows(4).any(|w| w == b"\r\n\r\n") && req.len() < 8192 {
                        let Ok(n) = stream.read(&mut buf).await else {
                            return;
                        };
                        if n == 0 {
                            break;
                        }
                        req.extend_from_slice(&buf[..n]);
                    }
                    let req_line = String::from_utf8_lossy(&req);
                    let path = req_line
                        .lines()
                        .next()
                        .and_then(|line| line.split_whitespace().nth(1))
                        .unwrap_or("/");
                    match handler(path) {
                        MockReply::Bytes {
                            status,
                            body,
                            content_length,
                            chunks,
                        } => {
                            let mut head = format!("HTTP/1.1 {status}\r\nConnection: close\r\n");
                            if let Some(len) = content_length {
                                let _ = write!(&mut head, "Content-Length: {len}\r\n");
                            }
                            head.push_str("\r\n");
                            if stream.write_all(head.as_bytes()).await.is_err() {
                                return;
                            }
                            if let Some(chunk_size) = chunks {
                                for piece in body.chunks(chunk_size.max(1)) {
                                    if stream.write_all(piece).await.is_err() {
                                        return;
                                    }
                                    let _ = stream.flush().await;
                                    tokio::time::sleep(Duration::from_millis(5)).await;
                                }
                            } else {
                                let _ = stream.write_all(&body).await;
                            }
                        }
                        MockReply::Redirect { location } => {
                            let resp = format!(
                                "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            );
                            let _ = stream.write_all(resp.as_bytes()).await;
                        }
                        MockReply::StallAfterFirstChunk {
                            first_chunk,
                            total_len,
                            first_sent,
                            release,
                        } => {
                            let head = format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {total_len}\r\nConnection: close\r\n\r\n"
                            );
                            if stream.write_all(head.as_bytes()).await.is_err() {
                                return;
                            }
                            if stream.write_all(&first_chunk).await.is_err() {
                                return;
                            }
                            let _ = stream.flush().await;
                            first_sent.notify_one();
                            release.notified().await;
                        }
                    }
                    let _ = stream.shutdown().await;
                });
            }
        });
        (format!("http://{addr}"), task)
    }

    #[test]
    fn release_source_and_version_are_strict_and_comparable() {
        assert_eq!(
            repository(" https://github.com/owner/aqd/releases/latest/ ").as_deref(),
            Some("owner/aqd")
        );
        for invalid in [
            "https://github.com.evil.test/a/b",
            "owner/../releases",
            "owner/repo?token=key",
            "owner/repo/other",
        ] {
            assert!(repository(invalid).is_none());
        }
        assert!(version("v0.10.0") > version("0.9.9"));
        assert_eq!(version("v0.1.0-rc.1"), None);
        assert_eq!(
            release_tag(
                "owner/aqd",
                "https://github.com/Owner/aqd/releases/tag/v0.2.0"
            ),
            Some("v0.2.0")
        );
        assert_eq!(
            release_tag("owner/aqd", "/owner/aqd/releases/tag/v0.2.0"),
            Some("v0.2.0")
        );
        for invalid in [
            "https://example.test/owner/aqd/releases/tag/v0.2.0",
            "/owner/unrelated/releases/tag/v0.2.0",
            "/owner/aqd/releases",
        ] {
            assert!(release_tag("owner/aqd", invalid).is_none());
        }
    }

    #[test]
    fn sha256_matches_nist_fips_180_4_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let msg = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
        let expected_msg = "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1";
        assert_eq!(sha256_hex(msg), expected_msg);

        // Verify streaming across arbitrary chunk boundaries (1-byte, 7-byte, block boundaries).
        for step in [1usize, 7, 13, 64] {
            let mut hasher = Sha256::new();
            for chunk in msg.chunks(step) {
                hasher.update(chunk);
            }
            assert_eq!(hasher.finalize_hex(), expected_msg);
        }
        for len in [55usize, 56, 63, 64, 65, 119, 120, 128] {
            let sample: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
            let oneshot = sha256_hex(&sample);
            let mut streamed = Sha256::new();
            for chunk in sample.chunks(3) {
                streamed.update(chunk);
            }
            assert_eq!(streamed.finalize_hex(), oneshot);
        }

        // NIST 1,000,000 'a's vector streamed in uneven chunks.
        let mut million = Sha256::new();
        let block = [b'a'; 1000];
        for _ in 0..1000 {
            million.update(&block);
        }
        assert_eq!(
            million.finalize_hex(),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    #[test]
    fn windows_installer_name_validates_strict_semver_tag() {
        assert_eq!(
            windows_installer_name("v1.4.0").as_deref(),
            Some("QuotaMochi-1.4.0-windows-x86_64-setup.exe")
        );
        assert_eq!(
            windows_installer_name("v0.10.2").as_deref(),
            Some("QuotaMochi-0.10.2-windows-x86_64-setup.exe")
        );
        for invalid in [
            "",
            "1.4.0",
            "vv1.4.0",
            "v01.4.0",
            "v1.04.0",
            "v1.4",
            "v1.4.0.1",
            "v1.4.0-rc.1",
            "v1.4.0/../evil",
            " v1.4.0",
        ] {
            assert_eq!(windows_installer_name(invalid), None, "tag={invalid:?}");
        }
    }

    #[test]
    fn parse_sha256sums_handles_formats_and_rejects_malformed() {
        let h1 = "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD";
        let h1_lower = h1.to_ascii_lowercase();
        let h2 = "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1";

        let sums = format!(
            "\u{feff}\n  \n{h1}  *QuotaMochi-1.4.0-windows-x86_64-setup.exe\r\n{h2}\tQuotaMochi-1.4.0-linux-x86_64.tar.gz\n"
        );
        assert_eq!(
            parse_sha256sums(&sums, "QuotaMochi-1.4.0-windows-x86_64-setup.exe").as_deref(),
            Some(h1_lower.as_str())
        );
        assert_eq!(
            parse_sha256sums(&sums, "QuotaMochi-1.4.0-linux-x86_64.tar.gz").as_deref(),
            Some(h2)
        );
        // Exact filename match only (no substring or suffix matching).
        assert_eq!(parse_sha256sums(&sums, "QuotaMochi-1.4.0"), None);
        assert_eq!(parse_sha256sums(&sums, ""), None);

        // Reject malformed hashes, missing whitespace, and conflicting duplicates.
        let bad = format!(
            "{}  QuotaMochi-1.4.0-windows-x86_64-setup.exe\n\
             {h2}0  QuotaMochi-1.4.0-windows-x86_64-setup.exe\n\
             {}  QuotaMochi-1.4.0-windows-x86_64-setup.exe\n\
             {h2}QuotaMochi-1.4.0-windows-x86_64-setup.exe\n",
            &h2[..63],
            "g".repeat(64)
        );
        assert_eq!(
            parse_sha256sums(&bad, "QuotaMochi-1.4.0-windows-x86_64-setup.exe"),
            None
        );

        let conflicting = format!(
            "{h1}  QuotaMochi-1.4.0-windows-x86_64-setup.exe\n{h2}  QuotaMochi-1.4.0-windows-x86_64-setup.exe\n"
        );
        assert_eq!(
            parse_sha256sums(&conflicting, "QuotaMochi-1.4.0-windows-x86_64-setup.exe"),
            None
        );
    }

    #[test]
    fn allowed_download_host_enforces_https_and_github_allowlist() {
        for ok in [
            "https://github.com/lexingtonhibiki/quotamochi/releases/download/v1.4.0/SHA256SUMS.txt",
            "https://github.com:443/lexingtonhibiki/quotamochi/releases/download/v1.4.0/SHA256SUMS.txt",
            "https://objects.githubusercontent.com/github-production-release-asset-2e65be/x",
            "https://release-assets.githubusercontent.com/github-production-release-asset/x",
            "https://github-releases.githubusercontent.com/123/asset",
        ] {
            assert!(allowed_download_host(&Url::parse(ok).unwrap()), "url={ok}");
        }
        for bad in [
            "http://github.com/owner/repo/releases/download/v1.4.0/SHA256SUMS.txt",
            "https://user@github.com/owner/repo/releases/download/v1.4.0/SHA256SUMS.txt",
            "https://:pass@objects.githubusercontent.com/asset",
            "https://github.com:8443/owner/repo/releases/download/v1.4.0/SHA256SUMS.txt",
            "https://github.com.evil.test/asset",
            "https://evil-github.com/asset",
            "https://raw.githubusercontent.com/owner/repo/main/SHA256SUMS.txt",
            "https://objects.githubusercontent.com./asset",
            "https://127.0.0.1/asset",
        ] {
            assert!(!allowed_download_host(&Url::parse(bad).unwrap()), "url={bad}");
        }
    }

    fn has_cjk_han(text: &str) -> bool {
        text.chars()
            .any(|c| matches!(c, '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}'))
    }

    #[test]
    fn download_and_check_error_messages_cover_all_10_languages_without_cjk_leaks() {
        let non_han_langs = [
            Language::En,
            Language::Ko,
            Language::Ru,
            Language::De,
            Language::Fr,
            Language::Es,
            Language::PtBr,
        ];
        for err in [
            DownloadError::InvalidTarget,
            DownloadError::Network,
            DownloadError::ChecksumUnavailable,
            DownloadError::ChecksumMismatch,
            DownloadError::TooLarge,
            DownloadError::Cancelled,
            DownloadError::Io,
        ] {
            let en = err.message(true);
            let zh = err.message(false);
            assert_eq!(en, err.message_lang(Language::En));
            assert_eq!(zh, err.message_lang(Language::ZhCn));
            assert!(!en.is_empty() && en.is_ascii());
            assert!(!zh.is_empty());
            assert_eq!(err.to_string(), en);
            for lang in Language::ALL {
                assert!(!err.message_lang(lang).is_empty(), "{err:?} {lang:?}");
            }
            for lang in non_han_langs {
                assert!(
                    !has_cjk_han(err.message_lang(lang)),
                    "CJK leak in {err:?} for {lang:?}: {}",
                    err.message_lang(lang)
                );
            }
        }

        for err in [
            CheckError::InvalidRepository,
            CheckError::ClientInit,
            CheckError::Network,
            CheckError::NotFound,
            CheckError::RateLimited,
            CheckError::UpstreamUnavailable,
            CheckError::NoPublicRelease,
            CheckError::InvalidRemoteTag,
            CheckError::InvalidCurrentVersion,
        ] {
            assert_eq!(err.message(true), err.message_lang(Language::En));
            assert_eq!(err.message(false), err.message_lang(Language::ZhCn));
            assert_eq!(err.to_string(), err.message_lang(Language::En));
            for lang in Language::ALL {
                assert!(!err.message_lang(lang).is_empty(), "{err:?} {lang:?}");
            }
            for lang in non_han_langs {
                assert!(
                    !has_cjk_han(err.message_lang(lang)),
                    "CJK leak in {err:?} for {lang:?}: {}",
                    err.message_lang(lang)
                );
            }
        }
    }

    #[tokio::test]
    async fn latest_checked_rejects_invalid_repository_with_typed_error() {
        assert_eq!(
            latest_checked("https://evil.example/a/b", "1.0.0").await,
            Err(CheckError::InvalidRepository)
        );
    }

    #[tokio::test]
    async fn download_windows_installer_validates_target_and_is_send() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().to_path_buf();
        let handle = tokio::spawn(async move {
            let cancel = Arc::new(AtomicBool::new(false));
            assert_eq!(
                download_windows_installer(
                    "bad/repo/extra",
                    "v1.4.0",
                    &dest,
                    Arc::clone(&cancel),
                    |_, _| {}
                )
                .await,
                Err(DownloadError::InvalidTarget)
            );
            assert_eq!(
                download_windows_installer_with_events(
                    "owner/repo",
                    "1.4.0",
                    &dest,
                    cancel,
                    |_| {}
                )
                .await,
                Err(DownloadError::InvalidTarget)
            );
        });
        handle.await.unwrap();
    }

    #[tokio::test]
    async fn e2e_download_verifies_sha256_follows_redirect_and_cleans_stale_files() {
        let filename = windows_installer_name("v1.5.0").unwrap();
        let payload: Vec<u8> = (0..(200 * 1024)).map(|i| ((i * 31) % 256) as u8).collect();
        let expected_hash = sha256_hex(&payload).to_ascii_uppercase();
        let sums = format!("{expected_hash}  *{filename}\n");

        let payload_srv = payload.clone();
        let sums_srv = sums.clone();
        let (base, server) = spawn_mock_server(move |path| match path {
            "/SHA256SUMS.txt" => MockReply::Bytes {
                status: "200 OK",
                body: sums_srv.as_bytes().to_vec(),
                content_length: Some(sums_srv.len() as u64),
                chunks: None,
            },
            "/installer" => MockReply::Redirect {
                location: "/cdn/installer.exe".into(),
            },
            "/cdn/installer.exe" => MockReply::Bytes {
                status: "200 OK",
                body: payload_srv.clone(),
                content_length: Some(payload_srv.len() as u64),
                chunks: Some(32 * 1024),
            },
            _ => MockReply::Bytes {
                status: "404 Not Found",
                body: Vec::new(),
                content_length: Some(0),
                chunks: None,
            },
        })
        .await;

        let dir = tempfile::tempdir().unwrap();
        let stale_old = dir.path().join("QuotaMochi-1.4.0-windows-x86_64-setup.exe");
        let stale_part = dir.path().join("QuotaMochi-1.4.0-windows-x86_64-setup.exe.part");
        let unrelated = dir.path().join("keep-me.txt");
        fs::write(&stale_old, b"old").await.unwrap();
        fs::write(&stale_part, b"partial").await.unwrap();
        fs::write(&unrelated, b"keep").await.unwrap();

        let events = Arc::new(Mutex::new(Vec::<DownloadEvent>::new()));
        let events_cb = Arc::clone(&events);
        let path = download_from_urls(
            Url::parse(&format!("{base}/SHA256SUMS.txt")).unwrap(),
            Url::parse(&format!("{base}/installer")).unwrap(),
            &filename,
            dir.path(),
            Arc::new(AtomicBool::new(false)),
            allowed_loopback_test_host,
            MAX_INSTALLER_BYTES,
            move |event| events_cb.lock().unwrap().push(event),
        )
        .await
        .unwrap();

        server.abort();
        assert_eq!(path, dir.path().join(&filename));
        assert_eq!(fs::read(&path).await.unwrap(), payload);
        assert!(!stale_old.exists());
        assert!(!stale_part.exists());
        assert!(!dir.path().join(format!("{filename}.part")).exists());
        assert!(unrelated.exists());

        let events = events.lock().unwrap();
        assert_eq!(
            events.first().copied(),
            Some(DownloadEvent::Progress {
                downloaded: 0,
                total: Some(payload.len() as u64)
            })
        );
        assert_eq!(events.last().copied(), Some(DownloadEvent::Verifying));
        assert!(events.iter().any(|e| {
            *e == DownloadEvent::Progress {
                downloaded: payload.len() as u64,
                total: Some(payload.len() as u64),
            }
        }));
    }

    #[tokio::test]
    async fn e2e_download_cache_hit_skips_installer_and_cleans_stale() {
        let filename = windows_installer_name("v1.5.0").unwrap();
        let payload = b"verified-cached-installer-bytes".to_vec();
        let sums = format!("{}  {filename}\n", sha256_hex(&payload));
        let installer_hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = Arc::clone(&installer_hits);

        let (base, server) = spawn_mock_server(move |path| match path {
            "/SHA256SUMS.txt" => MockReply::Bytes {
                status: "200 OK",
                body: sums.as_bytes().to_vec(),
                content_length: Some(sums.len() as u64),
                chunks: None,
            },
            "/installer" => {
                hits_srv.fetch_add(1, Ordering::SeqCst);
                MockReply::Bytes {
                    status: "500 Internal Server Error",
                    body: Vec::new(),
                    content_length: Some(0),
                    chunks: None,
                }
            }
            _ => MockReply::Bytes {
                status: "404 Not Found",
                body: Vec::new(),
                content_length: Some(0),
                chunks: None,
            },
        })
        .await;

        let dir = tempfile::tempdir().unwrap();
        let cached = dir.path().join(&filename);
        let stale = dir.path().join("QuotaMochi-1.3.0-windows-x86_64-setup.exe");
        fs::write(&cached, &payload).await.unwrap();
        fs::write(&stale, b"stale").await.unwrap();

        let events = Arc::new(Mutex::new(Vec::<DownloadEvent>::new()));
        let events_cb = Arc::clone(&events);
        let path = download_from_urls(
            Url::parse(&format!("{base}/SHA256SUMS.txt")).unwrap(),
            Url::parse(&format!("{base}/installer")).unwrap(),
            &filename,
            dir.path(),
            Arc::new(AtomicBool::new(false)),
            allowed_loopback_test_host,
            MAX_INSTALLER_BYTES,
            move |event| events_cb.lock().unwrap().push(event),
        )
        .await
        .unwrap();

        server.abort();
        assert_eq!(path, cached);
        assert_eq!(installer_hits.load(Ordering::SeqCst), 0);
        assert!(!stale.exists());
        assert_eq!(
            *events.lock().unwrap(),
            vec![
                DownloadEvent::Verifying,
                DownloadEvent::Progress {
                    downloaded: payload.len() as u64,
                    total: Some(payload.len() as u64),
                }
            ]
        );
    }

    #[tokio::test]
    async fn e2e_download_replaces_corrupt_existing_target() {
        let filename = windows_installer_name("v1.5.0").unwrap();
        let good = b"fresh-good-installer".to_vec();
        let sums = format!("{}  {filename}\n", sha256_hex(&good));
        let good_srv = good.clone();

        let (base, server) = spawn_mock_server(move |path| match path {
            "/SHA256SUMS.txt" => MockReply::Bytes {
                status: "200 OK",
                body: sums.as_bytes().to_vec(),
                content_length: Some(sums.len() as u64),
                chunks: None,
            },
            "/installer" => MockReply::Bytes {
                status: "200 OK",
                body: good_srv.clone(),
                content_length: Some(good_srv.len() as u64),
                chunks: None,
            },
            _ => MockReply::Bytes {
                status: "404 Not Found",
                body: Vec::new(),
                content_length: Some(0),
                chunks: None,
            },
        })
        .await;

        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join(&filename);
        fs::write(&target, b"corrupt-stale-bytes").await.unwrap();

        let path = download_from_urls(
            Url::parse(&format!("{base}/SHA256SUMS.txt")).unwrap(),
            Url::parse(&format!("{base}/installer")).unwrap(),
            &filename,
            dir.path(),
            Arc::new(AtomicBool::new(false)),
            allowed_loopback_test_host,
            MAX_INSTALLER_BYTES,
            |_| {},
        )
        .await
        .unwrap();

        server.abort();
        assert_eq!(path, target);
        assert_eq!(fs::read(&target).await.unwrap(), good);
    }

    #[tokio::test]
    async fn e2e_download_rejects_checksum_mismatch_and_deletes_part() {
        let filename = windows_installer_name("v1.5.0").unwrap();
        let sums = format!("{}  {filename}\n", sha256_hex(b"expected-installer"));

        let (base, server) = spawn_mock_server(move |path| match path {
            "/SHA256SUMS.txt" => MockReply::Bytes {
                status: "200 OK",
                body: sums.as_bytes().to_vec(),
                content_length: Some(sums.len() as u64),
                chunks: None,
            },
            "/installer" => MockReply::Bytes {
                status: "200 OK",
                body: b"tampered-installer".to_vec(),
                content_length: Some(18),
                chunks: None,
            },
            _ => MockReply::Bytes {
                status: "404 Not Found",
                body: Vec::new(),
                content_length: Some(0),
                chunks: None,
            },
        })
        .await;

        let dir = tempfile::tempdir().unwrap();
        let events = Arc::new(Mutex::new(Vec::<DownloadEvent>::new()));
        let events_cb = Arc::clone(&events);
        let result = download_from_urls(
            Url::parse(&format!("{base}/SHA256SUMS.txt")).unwrap(),
            Url::parse(&format!("{base}/installer")).unwrap(),
            &filename,
            dir.path(),
            Arc::new(AtomicBool::new(false)),
            allowed_loopback_test_host,
            MAX_INSTALLER_BYTES,
            move |event| events_cb.lock().unwrap().push(event),
        )
        .await;

        server.abort();
        assert_eq!(result, Err(DownloadError::ChecksumMismatch));
        assert_eq!(events.lock().unwrap().last().copied(), Some(DownloadEvent::Verifying));
        assert!(!dir.path().join(&filename).exists());
        assert!(!dir.path().join(format!("{filename}.part")).exists());
    }

    #[tokio::test]
    async fn e2e_download_cancels_mid_stream_and_deletes_part() {
        let filename = windows_installer_name("v1.5.0").unwrap();
        let sums = format!("{}  {filename}\n", sha256_hex(b"full-body"));
        let first_sent = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let first_sent_srv = Arc::clone(&first_sent);
        let release_srv = Arc::clone(&release);

        let (base, server) = spawn_mock_server(move |path| match path {
            "/SHA256SUMS.txt" => MockReply::Bytes {
                status: "200 OK",
                body: sums.as_bytes().to_vec(),
                content_length: Some(sums.len() as u64),
                chunks: None,
            },
            "/installer" => MockReply::StallAfterFirstChunk {
                first_chunk: vec![b'x'; 8192],
                total_len: 1024 * 1024,
                first_sent: Arc::clone(&first_sent_srv),
                release: Arc::clone(&release_srv),
            },
            _ => MockReply::Bytes {
                status: "404 Not Found",
                body: Vec::new(),
                content_length: Some(0),
                chunks: None,
            },
        })
        .await;

        let dir = tempfile::tempdir().unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_trigger = Arc::clone(&cancel);
        let killer = tokio::spawn(async move {
            first_sent.notified().await;
            tokio::time::sleep(Duration::from_millis(20)).await;
            cancel_trigger.store(true, Ordering::Relaxed);
        });

        let events = Arc::new(Mutex::new(Vec::<DownloadEvent>::new()));
        let events_cb = Arc::clone(&events);
        let result = download_from_urls(
            Url::parse(&format!("{base}/SHA256SUMS.txt")).unwrap(),
            Url::parse(&format!("{base}/installer")).unwrap(),
            &filename,
            dir.path(),
            cancel,
            allowed_loopback_test_host,
            MAX_INSTALLER_BYTES,
            move |event| events_cb.lock().unwrap().push(event),
        )
        .await;

        release.notify_waiters();
        let _ = killer.await;
        server.abort();
        assert_eq!(result, Err(DownloadError::Cancelled));
        assert!(!events.lock().unwrap().contains(&DownloadEvent::Verifying));
        assert!(!dir.path().join(&filename).exists());
        assert!(!dir.path().join(format!("{filename}.part")).exists());
    }

    #[tokio::test]
    async fn e2e_download_enforces_size_limit_redirects_and_checksum_availability() {
        let filename = windows_installer_name("v1.5.0").unwrap();
        let sums = format!("{}  {filename}\n", sha256_hex(b"small"));

        let (base, server) = spawn_mock_server(move |path| match path {
            "/SHA256SUMS.txt" => MockReply::Bytes {
                status: "200 OK",
                body: sums.as_bytes().to_vec(),
                content_length: Some(sums.len() as u64),
                chunks: None,
            },
            "/missing-sums" => MockReply::Bytes {
                status: "404 Not Found",
                body: Vec::new(),
                content_length: Some(0),
                chunks: None,
            },
            "/empty-sums" => MockReply::Bytes {
                status: "200 OK",
                body: b"deadbeef  other.exe\n".to_vec(),
                content_length: Some(20),
                chunks: None,
            },
            "/too-large-header" => MockReply::Bytes {
                status: "200 OK",
                body: Vec::new(),
                content_length: Some(MAX_INSTALLER_BYTES + 1),
                chunks: None,
            },
            "/too-large-stream" => MockReply::Bytes {
                status: "200 OK",
                body: vec![b'z'; 4096],
                content_length: None,
                chunks: Some(512),
            },
            "/bad-redirect" => MockReply::Redirect {
                location: "https://evil.example/setup.exe".into(),
            },
            "/hop-0" => MockReply::Redirect {
                location: "/hop-1".into(),
            },
            "/hop-1" => MockReply::Redirect {
                location: "/hop-2".into(),
            },
            "/hop-2" => MockReply::Redirect {
                location: "/hop-3".into(),
            },
            "/hop-3" => MockReply::Redirect {
                location: "/hop-4".into(),
            },
            "/hop-4" => MockReply::Redirect {
                location: "/hop-5".into(),
            },
            "/hop-5" => MockReply::Redirect {
                location: "/hop-6".into(),
            },
            "/hop-6" => MockReply::Bytes {
                status: "200 OK",
                body: b"small".to_vec(),
                content_length: Some(5),
                chunks: None,
            },
            _ => MockReply::Bytes {
                status: "404 Not Found",
                body: Vec::new(),
                content_length: Some(0),
                chunks: None,
            },
        })
        .await;

        let dir = tempfile::tempdir().unwrap();
        let sums_url = Url::parse(&format!("{base}/SHA256SUMS.txt")).unwrap();

        // Missing or non-matching SHA256SUMS.txt -> ChecksumUnavailable.
        assert_eq!(
            download_from_urls(
                Url::parse(&format!("{base}/missing-sums")).unwrap(),
                Url::parse(&format!("{base}/hop-6")).unwrap(),
                &filename,
                dir.path(),
                Arc::new(AtomicBool::new(false)),
                allowed_loopback_test_host,
                MAX_INSTALLER_BYTES,
                |_| {},
            )
            .await,
            Err(DownloadError::ChecksumUnavailable)
        );
        assert_eq!(
            download_from_urls(
                Url::parse(&format!("{base}/empty-sums")).unwrap(),
                Url::parse(&format!("{base}/hop-6")).unwrap(),
                &filename,
                dir.path(),
                Arc::new(AtomicBool::new(false)),
                allowed_loopback_test_host,
                MAX_INSTALLER_BYTES,
                |_| {},
            )
            .await,
            Err(DownloadError::ChecksumUnavailable)
        );

        // Oversized Content-Length -> TooLarge without creating .part.
        assert_eq!(
            download_from_urls(
                sums_url.clone(),
                Url::parse(&format!("{base}/too-large-header")).unwrap(),
                &filename,
                dir.path(),
                Arc::new(AtomicBool::new(false)),
                allowed_loopback_test_host,
                MAX_INSTALLER_BYTES,
                |_| {},
            )
            .await,
            Err(DownloadError::TooLarge)
        );
        assert!(!dir.path().join(format!("{filename}.part")).exists());

        // Streaming overflow without Content-Length -> TooLarge and cleans .part.
        assert_eq!(
            download_from_urls(
                sums_url.clone(),
                Url::parse(&format!("{base}/too-large-stream")).unwrap(),
                &filename,
                dir.path(),
                Arc::new(AtomicBool::new(false)),
                allowed_loopback_test_host,
                1024,
                |_| {},
            )
            .await,
            Err(DownloadError::TooLarge)
        );
        assert!(!dir.path().join(format!("{filename}.part")).exists());

        // Disallowed redirect host -> Network.
        assert_eq!(
            download_from_urls(
                sums_url.clone(),
                Url::parse(&format!("{base}/bad-redirect")).unwrap(),
                &filename,
                dir.path(),
                Arc::new(AtomicBool::new(false)),
                allowed_loopback_test_host,
                MAX_INSTALLER_BYTES,
                |_| {},
            )
            .await,
            Err(DownloadError::Network)
        );

        // 6 redirects exceed MAX_REDIRECTS (5) -> Network, while 5 redirects (/hop-1 -> /hop-6) succeed.
        assert_eq!(
            download_from_urls(
                sums_url.clone(),
                Url::parse(&format!("{base}/hop-0")).unwrap(),
                &filename,
                dir.path(),
                Arc::new(AtomicBool::new(false)),
                allowed_loopback_test_host,
                MAX_INSTALLER_BYTES,
                |_| {},
            )
            .await,
            Err(DownloadError::Network)
        );
        let ok_path = download_from_urls(
            sums_url,
            Url::parse(&format!("{base}/hop-1")).unwrap(),
            &filename,
            dir.path(),
            Arc::new(AtomicBool::new(false)),
            allowed_loopback_test_host,
            MAX_INSTALLER_BYTES,
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(fs::read(ok_path).await.unwrap(), b"small");

        server.abort();
    }
}
