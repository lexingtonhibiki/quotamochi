use std::cell::Cell;

use quota_core::config::Language;

thread_local! {
    static LANGUAGE: Cell<Language> = const { Cell::new(Language::ZhCn) };
}

pub fn set(language: Language) {
    LANGUAGE.set(language);
}

pub fn current() -> Language {
    LANGUAGE.get()
}

pub fn english() -> bool {
    !matches!(current(), Language::ZhCn | Language::ZhTw)
}

/// Returns the localized translation for `chinese` in the active language,
/// falling back to `english_text` (never Chinese) for unmapped non-Chinese locales.
pub fn text<'a>(chinese: &'a str, english_text: &'a str) -> &'a str {
    let lang = current();
    match lang {
        Language::ZhCn => chinese,
        Language::En => english_text,
        other => lookup(chinese, other).unwrap_or(english_text),
    }
}

/// Translates a canonical Chinese key into the active language (`target -> En -> key`).
pub fn tr(chinese: &str) -> &str {
    tr_lang(chinese, current())
}

/// Translates a canonical Chinese key into a specific `Language` (`target -> En -> key`).
pub fn tr_lang(chinese: &str, lang: Language) -> &str {
    if lang == Language::ZhCn {
        return chinese;
    }
    lookup(chinese, lang)
        .or_else(|| lookup(chinese, Language::En))
        .unwrap_or(chinese)
}

fn pick(lang: Language, table: [&'static str; 10]) -> &'static str {
    let idx = usize::from(lang.to_u8());
    let candidate = table.get(idx).copied().unwrap_or("");
    if !candidate.is_empty() {
        candidate
    } else {
        table[usize::from(Language::En.to_u8())]
    }
}

/// 10-language table indexed by `Language::to_u8()`:
/// `[0: ZhCn, 1: ZhTw, 2: En, 3: Ja, 4: Ko, 5: Ru, 6: De, 7: Fr, 8: Es, 9: PtBr]`.
const ENTRIES: &[(&str, [&str; 10])] = &[
    // --- Window & floating widget chrome ---
    ("QuotaMochi · 悬浮窗", [
        "QuotaMochi · 悬浮窗", "QuotaMochi · 懸浮窗", "QuotaMochi · Floating widget",
        "QuotaMochi · ウィジェット", "QuotaMochi · 플로팅 위젯", "QuotaMochi · Виджет",
        "QuotaMochi · Widget", "QuotaMochi · Widget", "QuotaMochi · Widget", "QuotaMochi · Widget",
    ]),
    ("演示", [
        "演示", "示範", "Demo", "デモ", "데모", "Демо", "Demo", "Démo", "Demo", "Demo",
    ]),
    ("展开悬浮窗", [
        "展开悬浮窗", "展開懸浮窗", "Expand widget", "ウィジェットを展開", "위젯 펼치기",
        "Развернуть виджет", "Widget aufklappen", "Déplier le widget", "Expandir widget", "Expandir widget",
    ]),
    ("暂无额度", [
        "暂无额度", "暫無額度", "No quota yet", "クォータなし", "할당량 없음",
        "Нет данных", "Kein Kontingent", "Aucun quota", "Sin cuota", "Sem cota",
    ]),
    ("暂无可用额度", [
        "暂无可用额度", "暫無可用額度", "No available quota", "利用可能なクォータなし", "사용 가능한 할당량 없음",
        "Нет доступной квоты", "Kein verfügbares Kontingent", "Aucun quota disponible", "Sin cuota disponible", "Sem cota disponível",
    ]),
    ("收起月额度", [
        "收起月额度", "收合月額度", "Fold monthly quota", "月間枠を折りたたむ", "월간 할당량 접기",
        "Свернуть месячную квоту", "Monatskontingent einklappen", "Replier le quota mensuel", "Ocultar cuota mensual", "Recolher cota mensal",
    ]),
    ("展开月额度", [
        "展开月额度", "展開月額度", "Expand monthly quota", "月間枠を展開", "월간 할당량 펼치기",
        "Показать месячную квоту", "Monatskontingent ausklappen", "Afficher le quota mensuel", "Mostrar cuota mensual", "Mostrar cota mensal",
    ]),
    ("刷新用量", [
        "刷新用量", "重新整理用量", "Refresh quotas", "クォータを更新", "할당량 새로고침",
        "Обновить квоты", "Kontingente aktualisieren", "Actualiser les quotas", "Actualizar cuotas", "Atualizar cotas",
    ]),
    ("切换穿透", [
        "切换穿透", "切換穿透", "Toggle click-through", "クリックスルー切替", "클릭 통과 전환",
        "Сквозные клики", "Durchklicken umschalten", "Basculer le clic traversant", "Alternar clic a través", "Alternar clique atravessado",
    ]),
    ("切换主题", [
        "切换主题", "切換主題", "Switch theme", "テーマを切替", "테마 변경",
        "Сменить тему", "Design wechseln", "Changer de thème", "Cambiar tema", "Alternar tema",
    ]),
    ("更多", [
        "更多", "更多", "More", "その他", "더 보기", "Ещё", "Mehr", "Plus", "Más", "Mais",
    ]),
    ("隐藏到托盘", [
        "隐藏到托盘", "隱藏至系統匣", "Hide to tray", "トレイに隠す", "트레이로 숨기기",
        "Свернуть в трей", "In den Infobereich ausblenden", "Masquer dans la barre", "Ocultar en la bandeja", "Ocultar na bandeja",
    ]),
    ("收成悬浮球", [
        "收成悬浮球", "收成懸浮球", "Switch to floating orb", "フローティングオーブへ", "플로팅 오브로 전환",
        "Свернуть в шар", "Als schwebende Kugel", "Passer en orbe flottant", "Cambiar a orbe flotante", "Mudar para esfera flutuante",
    ]),
    ("还原悬浮窗", [
        "还原悬浮窗", "還原懸浮窗", "Restore floating widget", "ウィジェットに戻す", "플로팅 위젯으로 복원",
        "Вернуть виджет", "Widget wiederherstellen", "Restaurer le widget", "Restaurar widget", "Restaurar widget",
    ]),
    ("打开悬浮窗", [
        "打开悬浮窗", "開啟懸浮窗", "Open floating widget", "ウィジェットを開く", "플로팅 위젯 열기",
        "Открыть виджет", "Widget öffnen", "Ouvrir le widget", "Abrir widget", "Abrir widget",
    ]),
    ("普通", [
        "普通", "一般", "Interactive", "通常", "일반", "Обычный", "Interaktiv", "Interactif", "Interactivo", "Interativo",
    ]),
    ("点击穿透", [
        "点击穿透", "點擊穿透", "Click-through", "クリックスルー", "클릭 통과",
        "Сквозные клики", "Durchklicken", "Clic traversant", "Clic a través", "Clique atravessado",
    ]),
    ("自动闪避", [
        "自动闪避", "自動閃避", "Auto-dodge", "自動回避", "자동 회피",
        "Авто-скрытие", "Auto-Ausweichen", "Esquive auto", "Auto-ocultar", "Desvio automático",
    ]),
    ("允许左 Ctrl + 左 Alt 临时操作", [
        "允许左 Ctrl + 左 Alt 临时操作", "允許左 Ctrl + 左 Alt 暫時操作", "Allow Left Ctrl + Left Alt to interact",
        "左 Ctrl + 左 Alt で一時操作を許可", "왼쪽 Ctrl + 왼쪽 Alt로 임시 조작 허용", "Разрешить Left Ctrl + Left Alt для взаимодействия",
        "Links-Strg + Links-Alt zum Bedienen erlauben", "Autoriser Ctrl G + Alt G pour interagir",
        "Permitir Ctrl izq. + Alt izq. para interactuar", "Permitir Ctrl esq. + Alt esq. para interagir",
    ]),
    ("纯显示 · 从托盘解锁", [
        "纯显示 · 从托盘解锁", "純顯示 · 從系統匣解鎖", "Display only · Unlock from tray",
        "表示のみ · トレイから解除", "표시 전용 · 트레이에서 잠금 해제", "Только показ · Разблокировка из трея",
        "Nur Anzeige · Über Infobereich entsperren", "Affichage seul · Déverrouiller depuis la barre",
        "Solo lectura · Desbloquear desde bandeja", "Somente exibição · Desbloquear na bandeja",
    ]),
    ("当前为普通模式", [
        "当前为普通模式", "目前為一般模式", "Normal mode selected", "通常モードです", "일반 모드 선택됨",
        "Выбран обычный режим", "Normalmodus aktiv", "Mode normal actif", "Modo normal activo", "Modo normal ativo",
    ]),
    ("缩放 90%", [
        "缩放 90%", "縮放 90%", "Scale 90%", "拡大率 90%", "배율 90%",
        "Масштаб 90%", "Skalierung 90%", "Échelle 90 %", "Escala 90 %", "Escala 90%",
    ]),
    ("缩放 100%", [
        "缩放 100%", "縮放 100%", "Scale 100%", "拡大率 100%", "배율 100%",
        "Масштаб 100%", "Skalierung 100%", "Échelle 100 %", "Escala 100 %", "Escala 100%",
    ]),
    ("缩放 115%", [
        "缩放 115%", "縮放 115%", "Scale 115%", "拡大率 115%", "배율 115%",
        "Масштаб 115%", "Skalierung 115%", "Échelle 115 %", "Escala 115 %", "Escala 115%",
    ]),
    ("置顶", [
        "置顶", "釘選在最上層", "Pin on top", "常に手前に表示", "항상 위에 고정",
        "Поверх всех окон", "Immer im Vordergrund", "Épingler au premier plan", "Fijar encima", "Fixar no topo",
    ]),
    ("消耗粒子特效", [
        "消耗粒子特效", "消耗粒子特效", "Quota burn effects", "消費パーティクル効果", "소모 파티클 효과",
        "Эффекты расхода", "Verbrauchs-Partikeleffekte", "Effets de consommation", "Efectos de consumo", "Efeitos de consumo",
    ]),
    ("立即换主题", [
        "立即换主题", "立即切換主題", "Rotate theme now", "今すぐテーマを切替", "지금 테마 전환",
        "Сменить тему сейчас", "Design jetzt wechseln", "Changer de thème maintenant", "Rotar tema ahora", "Trocar tema agora",
    ]),
    ("恢复动效", [
        "恢复动效", "恢復動效", "Resume effects", "エフェクトを再開", "효과 재개",
        "Возобновить эффекты", "Effekte fortsetzen", "Reprendre les effets", "Reanudar efectos", "Retomar efeitos",
    ]),
    ("暂停动效 1 小时", [
        "暂停动效 1 小时", "暫停動效 1 小時", "Pause effects for 1 hour", "エフェクトを1時間一時停止", "효과 1시간 일시정지",
        "Приостановить эффекты на 1 ч", "Effekte für 1 Std. pausieren", "Mettre les effets en pause (1 h)",
        "Pausar efectos 1 hora", "Pausar efeitos por 1 hora",
    ]),
    ("外观与设置", [
        "外观与设置", "外觀與設定", "Appearance & settings", "外観と設定", "외관 및 설정",
        "Внешний вид и настройки", "Darstellung & Einstellungen", "Apparence et paramètres",
        "Apariencia y ajustes", "Aparência e configurações",
    ]),
    ("连接账号", [
        "连接账号", "連結帳號", "Connect account", "アカウント接続", "계정 연결",
        "Подключить аккаунт", "Konto verbinden", "Connecter un compte", "Conectar cuenta", "Conectar conta",
    ]),
    ("选择显示项", [
        "选择显示项", "選擇顯示項目", "Choose display items", "表示項目を選択", "표시 항목 선택",
        "Выбрать элементы", "Anzeigeelemente wählen", "Choisir les éléments", "Elegir elementos", "Escolher itens",
    ]),
    ("余额", [
        "余额", "餘額", "Balance", "残高", "잔액", "Баланс", "Guthaben", "Solde", "Saldo", "Saldo",
    ]),
    // --- Burn tiers & theme preset names ---
    ("余烬", [
        "余烬", "餘燼", "Ember", "残り火", "잔불", "Уголь", "Glut", "Braise", "Brasa", "Brasa",
    ]),
    ("火苗", [
        "火苗", "火苗", "Flame", "炎", "불꽃", "Пламя", "Flamme", "Flamme", "Llama", "Chama",
    ]),
    ("喷射", [
        "喷射", "噴射", "Jet", "ジェット", "제트", "Поток", "Strahl", "Jet", "Chorro", "Jato",
    ]),
    ("纸白（亮色）", [
        "纸白（亮色）", "紙白（淺色）", "Paper light", "ペーパー（ライト）", "페이퍼 (라이트)",
        "Бумага (светлая)", "Papier (Hell)", "Papier (Clair)", "Papel (Claro)", "Papel (Claro)",
    ]),
    ("石墨", [
        "石墨", "石墨", "Graphite", "グラファイト", "그래파이트",
        "Графит", "Graphit", "Graphite", "Grafito", "Grafite",
    ]),
    ("高对比", [
        "高对比", "高對比", "High contrast", "ハイコントラスト", "고대비",
        "Высокий контраст", "Hoher Kontrast", "Contraste élevé", "Alto contraste", "Alto contraste",
    ]),
    ("晚霞", [
        "晚霞", "晚霞", "Dusk", "夕暮れ", "황혼", "Сумерки", "Dämmerung", "Crépuscule", "Ocaso", "Crepúsculo",
    ]),
    ("青玉", [
        "青玉", "青玉", "Jade", "翡翠", "비취", "Нефрит", "Jade", "Jade", "Jade", "Jade",
    ]),
    ("自定义", [
        "自定义", "自訂", "Personal", "カスタム", "사용자 지정",
        "Своя", "Benutzerdefiniert", "Personnalisé", "Personalizado", "Personalizado",
    ]),
    // --- Status labels & widget meta text ---
    ("正常", [
        "正常", "正常", "Healthy", "正常", "정상", "В норме", "Gesund", "Sain", "Normal", "Saudável",
    ]),
    ("待刷新", [
        "待刷新", "待更新", "Due", "更新待ち", "갱신 필요", "Пора обновить", "Fällig", "À actualiser", "Pendiente", "Pendente",
    ]),
    ("缓存", [
        "缓存", "快取", "Cached", "キャッシュ", "캐시됨", "Кэш", "Gecacht", "En cache", "En caché", "Em cache",
    ]),
    ("未知", [
        "未知", "未知", "Unknown", "不明", "알 수 없음", "Неизвестно", "Unbekannt", "Inconnu", "Desconocido", "Desconhecido",
    ]),
    ("已停用", [
        "已停用", "已停用", "Disabled", "無効", "비활성", "Отключено", "Deaktiviert", "Désactivé", "Desactivado", "Desativado",
    ]),
    ("需要安装 CLI", [
        "需要安装 CLI", "需要安裝 CLI", "CLI required", "CLI が必要", "CLI 필요",
        "Нужен CLI", "CLI erforderlich", "CLI requis", "CLI requerido", "CLI necessário",
    ]),
    ("等待登录", [
        "等待登录", "等待登入", "Sign-in required", "ログインが必要", "로그인 필요",
        "Требуется вход", "Anmeldung erforderlich", "Connexion requise", "Inicio de sesión requerido", "Login necessário",
    ]),
    ("无法读取额度", [
        "无法读取额度", "無法讀取額度", "Quota unavailable", "クォータ取得不可", "할당량 읽기 불가",
        "Квота недоступна", "Kontingent nicht verfügbar", "Quota indisponible", "Cuota no disponible", "Cota indisponível",
    ]),
    ("不支持自动查询", [
        "不支持自动查询", "不支援自動查詢", "Automatic checks unavailable", "自動取得に非対応", "자동 조회 미지원",
        "Автопроверка недоступна", "Auto-Abruf nicht unterstützt", "Vérification auto indisponible", "Sin consulta automática", "Sem consulta automática",
    ]),
    ("等待首次采样", [
        "等待首次采样", "等待首次取樣", "Waiting for first reading", "初回取得待ち", "첫 측정 대기 중",
        "Ожидание первого замера", "Warte auf ersten Abruf", "En attente du premier relevé", "Esperando primera lectura", "Aguardando primeira leitura",
    ]),
    ("缺少凭据", [
        "缺少凭据", "缺少憑證", "Credentials needed", "認証情報が必要", "자격 증명 필요",
        "Нужны учетные данные", "Anmeldedaten fehlen", "Identifiants requis", "Faltan credenciales", "Credenciais necessárias",
    ]),
    ("需要账号授权", [
        "需要账号授权", "需要帳號授權", "Authorization required", "認証が必要", "권한 승인 필요",
        "Нужна авторизация", "Autorisierung erforderlich", "Autorisation requise", "Autorización requerida", "Autorização necessária",
    ]),
    ("套餐权限不足", [
        "套餐权限不足", "方案權限不足", "Plan permission required", "プラン権限不足", "요금제 권한 부족",
        "Недостаточно прав тарифа", "Tarifberechtigung fehlt", "Droits du forfait insuffisants", "Permiso de plan insuficiente", "Permissão do plano insuficiente",
    ]),
    ("找不到 Codex CLI", [
        "找不到 Codex CLI", "找不到 Codex CLI", "Codex CLI unavailable", "Codex CLI が見つかりません", "Codex CLI를 찾을 수 없음",
        "Codex CLI не найден", "Codex CLI nicht gefunden", "Codex CLI introuvable", "Codex CLI no encontrado", "Codex CLI não encontrado",
    ]),
    ("采样已过期", [
        "采样已过期", "取樣已過期", "Reading expired", "データ期限切れ", "측정값 만료",
        "Данные устарели", "Abruf abgelaufen", "Relevé expiré", "Lectura expirada", "Leitura expirada",
    ]),
    ("更新失败", [
        "更新失败", "更新失敗", "Refresh failed", "更新に失敗", "새로고침 실패",
        "Ошибка обновления", "Aktualisierung fehlgeschlagen", "Échec de l'actualisation", "Error al actualizar", "Falha ao atualizar",
    ]),
    ("登录失效", [
        "登录失效", "登入失效", "Sign-in expired", "ログイン期限切れ", "로그인 만료",
        "Сеанс истёк", "Anmeldung abgelaufen", "Connexion expirée", "Sesión expirada", "Sessão expirada",
    ]),
    ("认证失效", [
        "认证失效", "驗證失效", "Sign-in expired", "認証期限切れ", "인증 만료",
        "Авторизация истекла", "Authentifizierung abgelaufen", "Authentification expirée", "Autenticación expirada", "Autenticação expirada",
    ]),
    ("采集失败", [
        "采集失败", "擷取失敗", "Collection failed", "取得に失敗", "수집 실패",
        "Ошибка сбора", "Abruf fehlgeschlagen", "Échec de collecte", "Error de lectura", "Falha na coleta",
    ]),
    ("请求限流", [
        "请求限流", "請求限流", "Rate limited", "レート制限中", "요청 제한됨",
        "Лимит запросов", "Rate-Limit erreicht", "Limite de requêtes", "Límite de solicitudes", "Limite de taxa atingido",
    ]),
    ("已用尽", [
        "已用尽", "已用盡", "Used up", "使い切り", "소진됨",
        "Исчерпано", "Aufgebraucht", "Épuisé", "Agotado", "Esgotado",
    ]),
    ("本次未返回", [
        "本次未返回", "本次未回傳", "Not returned this time", "今回未取得", "이번에 반환 안 됨",
        "Нет в этом ответе", "Diesmal nicht geliefert", "Non renvoyé cette fois", "No devuelto esta vez", "Não retornado desta vez",
    ]),
    ("恢复时间未知", [
        "恢复时间未知", "恢復時間未知", "Reset time unknown", "リセット時刻不明", "초기화 시간 알 수 없음",
        "Время сброса неизвестно", "Reset-Zeit unbekannt", "Heure de réinit. inconnue", "Hora de reinicio desconocida", "Hora de reinício desconhecida",
    ]),
    ("需要重新授权", [
        "需要重新授权", "需要重新授權", "Re-authorization needed", "再認証が必要", "재인증 필요",
        "Требуется повторный вход", "Erneute Autorisierung nötig", "Réautorisation requise", "Requiere reautorización", "Reautorização necessária",
    ]),
    ("上次观测", [
        "上次观测", "上次觀測", "Last sample", "前回取得", "최근 측정",
        "Последний замер", "Letzter Abruf", "Dernier relevé", "Última lectura", "Última leitura",
    ]),
    ("刻度表示按当前速度在重置前预计耗尽的位置。", [
        "刻度表示按当前速度在重置前预计耗尽的位置。",
        "刻度表示依目前速度在重置前預計耗盡的位置。",
        "The tick marks when quota would run out before reset.",
        "目盛りは現在のペースでリセット前に枯渇する予想位置を示します。",
        "눈금은 현재 속도로 초기화 전에 소진될 예상 지점을 나타냅니다.",
        "Метка показывает, когда квота иссякнет до сброса при текущем темпе.",
        "Die Markierung zeigt, wann das Kontingent vor dem Reset erschöpft wäre.",
        "Le repère indique quand le quota serait épuisé avant la réinitialisation.",
        "La marca indica cuándo se agotaría la cuota antes del reinicio.",
        "A marca indica quando a cota acabaria antes do reinício.",
    ]),
    // --- Account labels & demo names ---
    ("本机 Codex", [
        "本机 Codex", "本機 Codex", "Local Codex", "ローカル Codex", "로컬 Codex",
        "Локальный Codex", "Lokales Codex", "Codex local", "Codex local", "Codex local",
    ]),
    ("本机 OpenCode Go", [
        "本机 OpenCode Go", "本機 OpenCode Go", "Local OpenCode Go", "ローカル OpenCode Go", "로컬 OpenCode Go",
        "Локальный OpenCode Go", "Lokales OpenCode Go", "OpenCode Go local", "OpenCode Go local", "OpenCode Go local",
    ]),
    ("主账号", [
        "主账号", "主帳號", "Primary account", "メインアカウント", "기본 계정",
        "Основной аккаунт", "Hauptkonto", "Compte principal", "Cuenta principal", "Conta principal",
    ]),
    ("备用账号", [
        "备用账号", "備用帳號", "Spare account", "予備アカウント", "보조 계정",
        "Запасной аккаунт", "Reservekonto", "Compte secondaire", "Cuenta secundaria", "Conta reserva",
    ]),
    ("开发账号", [
        "开发账号", "開發帳號", "Development account", "開発アカウント", "개발 계정",
        "Аккаунт разработки", "Entwicklungskonto", "Compte de dev", "Cuenta de desarrollo", "Conta de dev",
    ]),
    ("设计工作区", [
        "设计工作区", "設計工作區", "Design workspace", "デザインワークスペース", "디자인 워크스페이스",
        "Рабочая область дизайна", "Design-Arbeitsbereich", "Espace Design", "Espacio de diseño", "Espaço de design",
    ]),
    ("备用工作区", [
        "备用工作区", "備用工作區", "Spare workspace", "予備ワークスペース", "보조 워크스페이스",
        "Запасная рабочая область", "Reserve-Arbeitsbereich", "Espace secondaire", "Espacio secundario", "Espaço reserva",
    ]),
    ("API 主账号", [
        "API 主账号", "API 主帳號", "Primary API account", "メイン API アカウント", "기본 API 계정",
        "Основной API-аккаунт", "Haupt-API-Konto", "Compte API principal", "Cuenta API principal", "Conta API principal",
    ]),
    ("API 备用账号", [
        "API 备用账号", "API 備用帳號", "Spare API account", "予備 API アカウント", "보조 API 계정",
        "Запасной API-аккаунт", "Reserve-API-Konto", "Compte API secondaire", "Cuenta API secundaria", "Conta API reserva",
    ]),
    // --- Updater & system messages ---
    ("无法保存更新设置。", [
        "无法保存更新设置。", "無法儲存更新設定。", "Could not save update settings.",
        "更新設定を保存できませんでした。", "업데이트 설정을 저장할 수 없습니다.",
        "Не удалось сохранить настройки обновлений.", "Update-Einstellungen konnten nicht gespeichert werden.",
        "Impossible d'enregistrer les paramètres de mise à jour.", "No se pudieron guardar los ajustes de actualización.",
        "Não foi possível salvar as configurações de atualização.",
    ]),
    ("无法启动版本检查。", [
        "无法启动版本检查。", "無法啟動版本檢查。", "Could not start the update check.",
        "更新チェックを開始できませんでした。", "업데이트 확인을 시작할 수 없습니다.",
        "Не удалось запустить проверку обновлений.", "Update-Prüfung konnte nicht gestartet werden.",
        "Impossible de lancer la vérification des mises à jour.", "No se pudo iniciar la búsqueda de actualizaciones.",
        "Não foi possível iniciar a verificação de atualizações.",
    ]),
    ("正在检查或下载更新，请稍候。", [
        "正在检查或下载更新，请稍候。", "正在檢查或下載更新，請稍候。", "An update check or download is already in progress. Please wait.",
        "更新の確認またはダウンロードが進行中です。しばらくお待ちください。", "업데이트 확인 또는 다운로드가 진행 중입니다. 잠시 기다려 주세요.",
        "Проверка или загрузка обновления уже выполняется. Подождите.", "Eine Update-Prüfung oder ein Download läuft bereits. Bitte warten.",
        "Une vérification ou un téléchargement de mise à jour est déjà en cours.", "Ya hay una comprobación o descarga de actualización en curso.",
        "Uma verificação ou download de atualização já está em andamento.",
    ]),
    ("当前没有可下载的新版本，请先检查更新。", [
        "当前没有可下载的新版本，请先检查更新。", "目前沒有可下載的新版本，請先檢查更新。", "No downloadable update is available. Check for updates first.",
        "ダウンロード可能な更新がありません。先に更新を確認してください。", "다운로드할 수 있는 새 버전이 없습니다. 먼저 업데이트를 확인하세요.",
        "Нет доступных обновлений для загрузки. Сначала проверьте наличие обновлений.", "Kein Update zum Herunterladen verfügbar. Suchen Sie zuerst nach Updates.",
        "Aucune mise à jour téléchargeable. Vérifiez d'abord les mises à jour.", "No hay ninguna actualización descargable. Busca actualizaciones primero.",
        "Nenhuma atualização disponível para download. Verifique atualizações primeiro.",
    ]),
    ("安装包尚未就绪，请先下载更新。", [
        "安装包尚未就绪，请先下载更新。", "安裝程式尚未就緒，請先下載更新。", "The verified installer is not ready yet. Download the update first.",
        "検証済みインストーラーの準備ができていません。先にダウンロードしてください。", "검증된 설치 프로그램이 준비되지 않았습니다. 먼저 다운로드하세요.",
        "Проверенный установщик ещё не готов. Сначала загрузите обновление.", "Das geprüfte Installationsprogramm ist noch nicht bereit. Bitte zuerst herunterladen.",
        "L'installateur vérifié n'est pas prêt. Téléchargez d'abord la mise à jour.", "El instalador verificado aún no está listo. Descarga la actualización primero.",
        "O instalador verificado ainda não está pronto. Baixe a atualização primeiro.",
    ]),
    ("已下载的安装包不存在，请重新下载。", [
        "已下载的安装包不存在，请重新下载。", "已下載的安裝程式不存在，請重新下載。", "The downloaded installer is missing. Please download it again.",
        "ダウンロードしたインストーラーが見つかりません。再度ダウンロードしてください。", "다운로드한 설치 파일이 없습니다. 다시 다운로드하세요.",
        "Загруженный установщик не найден. Загрузите его снова.", "Die heruntergeladene Installationsdatei fehlt. Bitte erneut herunterladen.",
        "L'installateur téléchargé est introuvable. Veuillez le retélécharger.", "Falta el instalador descargado. Vuelve a descargarlo.",
        "O instalador baixado não foi encontrado. Baixe-o novamente.",
    ]),
    ("无法启动更新安装程序。可重试点击「立即安装」或前往发布页手动安装。", [
        "无法启动更新安装程序。可重试点击「立即安装」或前往发布页手动安装。",
        "無法啟動更新安裝程式。可重試「立即安裝」或前往發佈頁手動安裝。",
        "Could not launch the update installer. Retry Install now or download from Releases.",
        "更新インストーラーを起動できませんでした。再試行するかリリースページから手動で入手してください。",
        "업데이트 설치 프로그램을 실행할 수 없습니다. 다시 시도하거나 릴리스 페이지에서 수동 설치하세요.",
        "Не удалось запустить установщик. Повторите попытку или скачайте его на странице релизов.",
        "Installationsprogramm konnte nicht gestartet werden. Erneut versuchen oder manuell von Releases laden.",
        "Impossible de lancer l'installateur. Réessayez ou téléchargez depuis la page des versions.",
        "No se pudo iniciar el instalador. Reintenta o descárgalo manualmente desde Releases.",
        "Não foi possível iniciar o instalador. Tente novamente ou baixe na página de versões.",
    ]),
    ("无法打开本机配置目录。", [
        "无法打开本机配置目录。", "無法開啟本機設定目錄。", "Could not open the local profile folder.",
        "ローカル設定フォルダを開けませんでした。", "로컬 프로필 폴더를 열 수 없습니다.",
        "Не удалось открыть локальную папку профиля.", "Lokaler Profilordner konnte nicht geöffnet werden.",
        "Impossible d'ouvrir le dossier de profil local.", "No se pudo abrir la carpeta de perfil local.",
        "Não foi possível abrir a pasta de perfil local.",
    ]),
    ("无法打开默认浏览器。", [
        "无法打开默认浏览器。", "無法開啟預設瀏覽器。", "Could not open the default browser.",
        "既定のブラウザを開けませんでした。", "기본 브라우저를 열 수 없습니다.",
        "Не удалось открыть браузер по умолчанию.", "Standardbrowser konnte nicht geöffnet werden.",
        "Impossible d'ouvrir le navigateur par défaut.", "No se pudo abrir el navegador predeterminado.",
        "Não foi possível abrir o navegador padrão.",
    ]),
    ("无法展开悬浮窗。", [
        "无法展开悬浮窗。", "無法展開懸浮窗。", "Could not expand the widget.",
        "ウィジェットを展開できませんでした。", "위젯을 펼칠 수 없습니다.",
        "Не удалось развернуть виджет.", "Widget konnte nicht aufgeklappt werden.",
        "Impossible de déplier le widget.", "No se pudo expandir el widget.",
        "Não foi possível expandir o widget.",
    ]),
    ("无法切换悬浮窗穿透状态。", [
        "无法切换悬浮窗穿透状态。", "無法切換懸浮窗穿透狀態。", "Could not change widget click-through.",
        "クリックスルー状態を切り替えられませんでした。", "위젯 클릭 통과 상태를 변경할 수 없습니다.",
        "Не удалось переключить сквозные клики.", "Durchklick-Modus konnte nicht geändert werden.",
        "Impossible de modifier le clic traversant.", "No se pudo cambiar el modo clic a través.",
        "Não foi possível alterar o clique atravessado.",
    ]),
    ("布局已应用。", [
        "布局已应用。", "版面配置已套用。", "Layout applied.",
        "レイアウトを適用しました。", "레이아웃이 적용되었습니다.",
        "Макет применён.", "Layout angewendet.", "Disposition appliquée.", "Diseño aplicado.", "Layout aplicado.",
    ]),
    ("请选择另一套可轮换的主题。", [
        "请选择另一套可轮换的主题。", "請選擇另一套可輪替的主題。", "Select another theme for rotation.",
        "ローテーション用に別のテーマを選択してください。", "순환할 다른 테마를 선택하세요.",
        "Выберите другую тему для чередования.", "Wählen Sie ein weiteres Design für den Wechsel.",
        "Sélectionnez un autre thème pour la rotation.", "Selecciona otro tema para rotar.",
        "Selecione outro tema para alternância.",
    ]),
    ("无法生成背景预览。", [
        "无法生成背景预览。", "無法產生背景預覽。", "Could not prepare the background image.",
        "背景プレビューを生成できませんでした。", "배경 미리보기를 준비할 수 없습니다.",
        "Не удалось подготовить фоновое изображение.", "Hintergrundbild konnte nicht vorbereitet werden.",
        "Impossible de préparer l'image d'arrière-plan.", "No se pudo preparar la imagen de fondo.",
        "Não foi possível preparar a imagem de fundo.",
    ]),
    ("额度账本已在另一处更新，请按当前顺序重新操作。", [
        "额度账本已在另一处更新，请按当前顺序重新操作。", "額度帳本已在另一處更新，請依目前順序重新操作。",
        "The quota ledger changed elsewhere. Retry using the current order.",
        "クォータ一覧が別の場所で更新されました。最新の順序で再試行してください。",
        "할당량 목록이 다른 곳에서 변경되었습니다. 현재 순서로 다시 시도하세요.",
        "Список квот был изменён в другом месте. Повторите с текущим порядком.",
        "Die Kontingentliste wurde anderswo geändert. Bitte mit aktueller Reihenfolge erneut versuchen.",
        "La liste des quotas a été modifiée ailleurs. Réessayez avec l'ordre actuel.",
        "La lista de cuotas cambió en otro lugar. Reintenta con el orden actual.",
        "A lista de cotas foi alterada em outro local. Tente novamente com a ordem atual.",
    ]),
    // --- Credit pool messages ---
    ("无法保存积分池设置。", [
        "无法保存积分池设置。", "無法儲存積分池設定。", "Could not save credit pool settings.",
        "クレジットプール設定を保存できませんでした。", "크레딧 풀 설정을 저장할 수 없습니다.",
        "Не удалось сохранить настройки пула кредитов.", "Kreditpool-Einstellungen konnten nicht gespeichert werden.",
        "Impossible d'enregistrer les paramètres du pool de crédits.", "No se pudieron guardar los ajustes del pool de créditos.",
        "Não foi possível salvar as configurações do pool de créditos.",
    ]),
    ("演示模式下已暂停积分池同步与修改，请先退出演示。", [
        "演示模式下已暂停积分池同步与修改，请先退出演示。", "示範模式下已暫停積分池同步與修改，請先退出示範。",
        "Credit pool sync and edits are paused in Demo mode. Exit Demo first.",
        "デモモード中はクレジットプールの同期・編集が一時停止されています。デモを終了してください。",
        "데모 모드에서는 크레딧 풀 동기화 및 편집이 일시 중지됩니다. 먼저 데모를 종료하세요.",
        "Синхронизация и изменение пулов приостановлены в демо-режиме. Сначала выйдите из демо.",
        "Synchronisierung und Bearbeitung von Kreditpools sind im Demo-Modus pausiert.",
        "La synchronisation et l'édition des pools sont en pause en mode démo.",
        "La sincronización y edición de pools está pausada en modo demo.",
        "A sincronização e edição de pools está pausada no modo demo.",
    ]),
    ("未找到此积分池。", [
        "未找到此积分池。", "找不到此積分池。", "Unknown credit pool.",
        "クレジットプールが見つかりません。", "알 수 없는 크레딧 풀입니다.",
        "Пул кредитов не найден.", "Unbekannter Kreditpool.",
        "Pool de crédits introuvable.", "Pool de créditos desconocido.", "Pool de créditos desconhecido.",
    ]),
    ("请填写剩余额度或至少一条有效批次。", [
        "请填写剩余额度或至少一条有效批次。", "請填寫剩餘額度或至少一筆有效批次。",
        "Enter a remaining balance or at least one credit lot.",
        "残高または有効なクレジットロットを1件以上入力してください。",
        "잔여 크레딧 또는 유효한 로트를 하나 이상 입력하세요.",
        "Укажите остаток или хотя бы один действительный лот.",
        "Geben Sie ein Restguthaben oder mindestens ein gültiges Paket ein.",
        "Saisissez un solde restant ou au moins un lot de crédits valide.",
        "Introduce un saldo restante o al menos un lote válido.",
        "Informe um saldo restante ou pelo menos um lote de créditos válido.",
    ]),
    ("请检查总额与余额，剩余额度不能大于总额。", [
        "请检查总额与余额，剩余额度不能大于总额。", "請檢查總額與餘額，剩餘額度不可大於總額。",
        "Check total and remaining amounts; remaining cannot exceed total.",
        "合計と残高を確認してください。残高は合計を超えられません。",
        "총액과 잔액을 확인하세요. 잔액은 총액을 초과할 수 없습니다.",
        "Проверьте сумму и остаток: остаток не может превышать итог.",
        "Prüfen Sie Gesamt- und Restbetrag; der Rest darf das Gesamt nicht übersteigen.",
        "Vérifiez le total et le solde : le restant ne peut pas dépasser le total.",
        "Comprueba el total y el saldo: el restante no puede superar al total.",
        "Verifique o total e o saldo: o restante não pode exceder o total.",
    ]),
    ("批次有效期无效，请检查到期日期设置。", [
        "批次有效期无效，请检查到期日期设置。", "批次有效期無效，請檢查到期日設定。",
        "Invalid lot expiry. Check the expiration date settings.",
        "ロットの有効期限が無効です。期限日を確認してください。",
        "로트 만료일이 유효하지 않습니다. 만료 날짜를 확인하세요.",
        "Некорректный срок действия лота. Проверьте дату истечения.",
        "Ungültiges Ablaufdatum des Pakets. Bitte Datum prüfen.",
        "Expiration du lot invalide. Vérifiez la date d'échéance.",
        "Caducidad del lote no válida. Revisa la fecha de vencimiento.",
        "Validade do lote inválida. Verifique a data de expiração.",
    ]),
    ("积分记录无效，请检查输入内容。", [
        "积分记录无效，请检查输入内容。", "積分紀錄無效，請檢查輸入內容。",
        "Invalid credit pool record. Please check your input.",
        "クレジット記録が無効です。入力内容を確認してください。",
        "유효하지 않은 크레딧 기록입니다. 입력 내용을 확인하세요.",
        "Некорректная запись пула кредитов. Проверьте ввод.",
        "Ungültiger Kreditpool-Eintrag. Bitte Eingabe prüfen.",
        "Enregistrement de pool invalide. Vérifiez votre saisie.",
        "Registro de pool no válido. Revisa los datos.",
        "Registro de pool inválido. Verifique os dados informados.",
    ]),
    ("登录已失效，自动同步已暂停。请点击「重新登录」恢复同步。", [
        "登录已失效，自动同步已暂停。请点击「重新登录」恢复同步。", "登入已失效，自動同步已暫停。請點擊「重新登入」恢復同步。",
        "Sign-in expired and automatic sync is paused. Click Sign in again to reconnect.",
        "ログイン期限が切れ、自動同期を一時停止しました。再ログインして再開してください。",
        "로그인이 만료되어 자동 동기화가 일시 중지되었습니다. 다시 로그인하여 재연결하세요.",
        "Вход истёк, автосинхронизация приостановлена. Войдите снова для восстановления.",
        "Anmeldung abgelaufen, Auto-Sync pausiert. Erneut anmelden zum Verbinden.",
        "Session expirée, synchronisation auto en pause. Reconnectez-vous.",
        "Sesión expirada y sincronización en pausa. Inicia sesión de nuevo.",
        "Sessão expirada e sincronização pausada. Faça login novamente.",
    ]),
    ("读取超时，已保留上次记录，稍后将自动重试。", [
        "读取超时，已保留上次记录，稍后将自动重试。", "讀取逾時，已保留上次紀錄，稍後將自動重試。",
        "Credit sync timed out. Keeping the last reading and will retry later.",
        "同期がタイムアウトしました。前回の値を保持し、後ほど自動再試行します。",
        "동기화 시간이 초과되었습니다. 이전 기록을 유지하고 나중에 다시 시도합니다.",
        "Превышено время ожидания. Сохранены прежние данные, повтор позже.",
        "Zeitüberschreitung beim Sync. Letzter Stand bleibt erhalten, späterer Neuversuch.",
        "Délai de synchronisation dépassé. Dernier relevé conservé, nouvel essai plus tard.",
        "Tiempo de espera agotado. Se conserva la última lectura y se reintentará.",
        "Tempo limite excedido. Mantendo a última leitura e tentando novamente depois.",
    ]),
    ("暂时无法连接官方页面，已保留上次记录，稍后将自动重试。", [
        "暂时无法连接官方页面，已保留上次记录，稍后将自动重试。", "暫時無法連線官方頁面，已保留上次紀錄，稍後將自動重試。",
        "Could not reach the official billing page. Keeping the last reading and will retry later.",
        "公式ページに接続できませんでした。前回の値を保持し、後ほど再試行します。",
        "공식 결제 페이지에 연결할 수 없습니다. 이전 기록을 유지하고 나중에 다시 시도합니다.",
        "Не удалось открыть страницу биллинга. Сохранены прежние данные, повтор позже.",
        "Abrechnungsseite nicht erreichbar. Letzter Stand bleibt erhalten, späterer Neuversuch.",
        "Page officielle inaccessible. Dernier relevé conservé, nouvel essai plus tard.",
        "No se pudo conectar a la página oficial. Se conserva la última lectura.",
        "Não foi possível acessar a página oficial. Mantendo a última leitura.",
    ]),
    ("Harness 积分采集失败，已保留上次记录，稍后将自动重试。", [
        "Harness 积分采集失败，已保留上次记录，稍后将自动重试。",
        "Harness 積分擷取失敗，已保留上次紀錄，稍後將自動重試。",
        "Custom harness credit sync failed. Keeping the last reading and will retry later.",
        "カスタム Harness の取得に失敗しました。前回の値を保持し、後ほど再試行します。",
        "사용자 지정 Harness 수집에 실패했습니다. 이전 기록을 유지하고 나중에 다시 시도합니다.",
        "Ошибка сбора через Harness. Сохранены прежние данные, повтор позже.",
        "Benutzerdefinierter Harness-Abruf fehlgeschlagen. Letzter Stand bleibt erhalten.",
        "Échec de la collecte Harness. Dernier relevé conservé, nouvel essai plus tard.",
        "Falló la lectura del Harness. Se conserva la última lectura y se reintentará.",
        "Falha na coleta via Harness. Mantendo a última leitura e tentando depois.",
    ]),
    ("Harness 返回的积分数据格式无效，已保留上次记录。", [
        "Harness 返回的积分数据格式无效，已保留上次记录。",
        "Harness 回傳的積分資料格式無效，已保留上次紀錄。",
        "Custom harness returned invalid credit pool data. Keeping the last reading.",
        "Harness が無効なクレジットデータを返しました。前回の値を保持します。",
        "Harness가 잘못된 크레딧 데이터를 반환했습니다. 이전 기록을 유지합니다.",
        "Harness вернул некорректные данные пула. Сохранены прежние данные.",
        "Harness lieferte ungültige Kreditpool-Daten. Letzter Stand bleibt erhalten.",
        "Le Harness a renvoyé des données invalides. Dernier relevé conservé.",
        "El Harness devolvió datos no válidos. Se conserva la última lectura.",
        "O Harness retornou dados inválidos. Mantendo a última leitura.",
    ]),
    ("认证失效或缺少凭据，自动同步已暂停。", [
        "认证失效或缺少凭据，自动同步已暂停。",
        "驗證失效或缺少憑證，自動同步已暫停。",
        "Authentication failed or credentials are missing. Automatic sync is paused.",
        "認証エラーまたは認証情報不足のため、自動同期を一時停止しました。",
        "인증 실패 또는 자격 증명 누락으로 자동 동기화가 일시 중지되었습니다.",
        "Ошибка авторизации или нет учётных данных. Автосинхронизация приостановлена.",
        "Authentifizierung fehlgeschlagen oder Anmeldedaten fehlen. Auto-Sync pausiert.",
        "Authentification échouée ou identifiants manquants. Synchro auto en pause.",
        "Fallo de autenticación o faltan credenciales. Sincronización pausada.",
        "Falha na autenticação ou credenciais ausentes. Sincronização pausada.",
    ]),
    ("此积分池仅支持手动记录，无需开启自动同步。", [
        "此积分池仅支持手动记录，无需开启自动同步。", "此積分池僅支援手動紀錄，無須開啟自動同步。",
        "This credit pool uses manual recording and does not support automatic sync.",
        "このクレジットプールは手動記録専用のため、自動同期は利用できません。",
        "이 크레딧 풀은 수동 기록 전용이며 자동 동기화를 지원하지 않습니다.",
        "Этот пул поддерживает только ручной ввод без автосинхронизации.",
        "Dieser Kreditpool nutzt manuelle Erfassung und unterstützt keinen Auto-Sync.",
        "Ce pool utilise la saisie manuelle et ne prend pas en charge la synchro auto.",
        "Este pool usa registro manual y no admite sincronización automática.",
        "Este pool usa registro manual e não oferece sincronização automática.",
    ]),
    ("请先点击「登录并同步」完成连接。", [
        "请先点击「登录并同步」完成连接。", "請先點擊「登入並同步」完成連結。",
        "Sign in and sync first to connect this pool.",
        "先に「ログインして同期」で接続を完了してください。",
        "먼저 '로그인 및 동기화'를 눌러 연결을 완료하세요.",
        "Сначала нажмите «Войти и синхронизировать» для подключения.",
        "Melden Sie sich zuerst an und synchronisieren Sie, um diesen Pool zu verbinden.",
        "Connectez-vous et synchronisez d'abord pour activer ce pool.",
        "Inicia sesión y sincroniza primero para conectar este pool.",
        "Faça login e sincronize primeiro para conectar este pool.",
    ]),
    ("请先等待或取消当前同步。", [
        "请先等待或取消当前同步。", "請先等待或取消目前同步。",
        "Wait for or cancel the active sync first.",
        "実行中の同期が完了するまで待つかキャンセルしてください。",
        "진행 중인 동기화를 기다리거나 먼저 취소하세요.",
        "Сначала дождитесь завершения или отмените текущую синхронизацию.",
        "Warten Sie die aktive Synchronisierung ab oder brechen Sie sie ab.",
        "Attendez la fin de la synchronisation ou annulez-la d'abord.",
        "Espera o cancela primero la sincronización activa.",
        "Aguarde ou cancele a sincronização ativa primeiro.",
    ]),
    ("自动同步已开启。如需手动记录，请先暂停自动同步。", [
        "自动同步已开启。如需手动记录，请先暂停自动同步。", "自動同步已開啟。如需手動紀錄，請先暫停自動同步。",
        "Automatic sync is active. Pause automatic sync before saving a manual record.",
        "自動同期が有効です。手動記録を保存する前に自動同期を一時停止してください。",
        "자동 동기화가 활성화되어 있습니다. 수동 기록을 저장하려면 먼저 일시 중지하세요.",
        "Автосинхронизация включена. Приостановите её перед ручным вводом.",
        "Auto-Sync ist aktiv. Pausieren Sie ihn vor dem manuellen Speichern.",
        "La synchro auto est active. Mettez-la en pause avant une saisie manuelle.",
        "La sincronización automática está activa. Páusala antes de guardar manualmente.",
        "A sincronização automática está ativa. Pause-a antes de salvar manualmente.",
    ]),
    ("正在同步中，请稍候或先取消当前同步。", [
        "正在同步中，请稍候或先取消当前同步。", "正在同步中，請稍候或先取消目前同步。",
        "Sync is already in progress. Wait or cancel it first.",
        "同期が進行中です。完了を待つかキャンセルしてください。",
        "동기화가 이미 진행 중입니다. 기다리거나 취소하세요.",
        "Синхронизация уже выполняется. Подождите или отмените её.",
        "Synchronisierung läuft bereits. Bitte warten oder abbrechen.",
        "Synchronisation déjà en cours. Patientez ou annulez-la.",
        "Ya hay una sincronización en curso. Espera o cancélala.",
        "Sincronização já em andamento. Aguarde ou cancele.",
    ]),
    ("此积分池暂不支持网页自动同步，请使用手动记录。", [
        "此积分池暂不支持网页自动同步，请使用手动记录。", "此積分池暫不支援網頁自動同步，請使用手動紀錄。",
        "This credit pool does not support automatic web sync yet. Use manual recording instead.",
        "このクレジットプールは Web 自動同期に未対応です。手動記録をご利用ください。",
        "이 크레딧 풀은 웹 자동 동기화를 아직 지원하지 않습니다. 수동 기록을 사용하세요.",
        "Веб-синхронизация для этого пула пока не поддерживается. Используйте ручной ввод.",
        "Web-Auto-Sync wird für diesen Pool noch nicht unterstützt. Bitte manuell erfassen.",
        "La synchro web n'est pas encore disponible pour ce pool. Utilisez la saisie manuelle.",
        "Este pool aún no admite sincronización web. Usa el registro manual.",
        "Este pool ainda não suporta sincronização web. Use o registro manual.",
    ]),
    ("检测到符号链接或目录联接，已拒绝清理以保护本机文件。", [
        "检测到符号链接或目录联接，已拒绝清理以保护本机文件。", "偵測到符號連結或目錄聯結，已拒絕清理以保護本機檔案。",
        "Refused to remove a symlink or NTFS junction to protect local files.",
        "ローカルファイル保護のため、シンボリックリンク／ジャンクションの削除を拒否しました。",
        "로컬 파일 보호를 위해 심볼릭 링크 또는 NTFS 정션 삭제를 거부했습니다.",
        "Отказ от удаления символической ссылки или точки соединения для защиты файлов.",
        "Löschen eines Symlinks/Junctions zum Schutz lokaler Dateien verweigert.",
        "Suppression d'un lien symbolique/jonction refusée pour protéger les fichiers locaux.",
        "Se rechazó eliminar un enlace simbólico o unión NTFS para proteger tus archivos.",
        "Recusada a remoção de link simbólico/junção NTFS para proteger arquivos locais.",
    ]),
    // --- Account & validation messages ---
    ("短名需为 1~20 字，且不能包含控制字符。", [
        "短名需为 1~20 字，且不能包含控制字符。", "短名須為 1~20 字，且不可包含控制字元。",
        "Short name must be 1–20 characters with no control characters.",
        "短縮名は制御文字を含まない 1〜20 文字で入力してください。",
        "짧은 이름은 제어 문자 없이 1~20자여야 합니다.",
        "Короткое имя должно содержать 1–20 символов без управляющих знаков.",
        "Kurzname muss 1–20 Zeichen ohne Steuerzeichen enthalten.",
        "Le nom court doit comporter 1 à 20 caractères sans caractère de contrôle.",
        "El nombre corto debe tener entre 1 y 20 caracteres sin caracteres de control.",
        "O nome curto deve ter de 1 a 20 caracteres sem caracteres de controle.",
    ]),
    ("短名对应的分组无效。", [
        "短名对应的分组无效。", "短名對應的分組無效。", "Invalid group identifier for short name.",
        "短縮名に対応するグループ ID が無効です。", "짧은 이름에 해당하는 그룹 ID가 유효하지 않습니다.",
        "Некорректный идентификатор группы для короткого имени.", "Ungültige Gruppen-ID für den Kurznamen.",
        "Identifiant de groupe invalide pour le nom court.", "Identificador de grupo no válido para el nombre corto.",
        "Identificador de grupo inválido para o nome curto.",
    ]),
    ("未找到此账号。", [
        "未找到此账号。", "找不到此帳號。", "Account not found.",
        "アカウントが見つかりません。", "계정을 찾을 수 없습니다.",
        "Аккаунт не найден.", "Konto nicht gefunden.",
        "Compte introuvable.", "Cuenta no encontrada.", "Conta não encontrada.",
    ]),
    ("此本机登录已被另一个账号使用。", [
        "此本机登录已被另一个账号使用。", "此本機登入已被另一個帳號使用。",
        "This local sign-in is already linked to another account.",
        "このローカルログインは既に別のアカウントに紐付いています。",
        "이 로컬 로그인은 이미 다른 계정에 연결되어 있습니다.",
        "Этот локальный вход уже связан с другим аккаунтом.",
        "Diese lokale Anmeldung ist bereits mit einem anderen Konto verknüpft.",
        "Cette connexion locale est déjà liée à un autre compte.",
        "Este inicio de sesión local ya está vinculado a otra cuenta.",
        "Este login local já está vinculado a outra conta.",
    ]),
    ("无法打开本机登录程序。", [
        "无法打开本机登录程序。", "無法開啟本機登入程式。", "Could not open the local sign-in program.",
        "ローカルログインプログラムを起動できませんでした。", "로컬 로그인 프로그램을 실행할 수 없습니다.",
        "Не удалось запустить локальную программу входа.", "Lokales Anmeldeprogramm konnte nicht gestartet werden.",
        "Impossible de lancer le programme de connexion local.", "No se pudo abrir el programa de inicio de sesión local.",
        "Não foi possível abrir o programa de login local.",
    ]),
    ("暂未找到可复用的登录。请选择左侧平台，按平台步骤登录或粘贴密钥。", [
        "暂未找到可复用的登录。请选择左侧平台，按平台步骤登录或粘贴密钥。",
        "暫未找到可重複使用的登入。請選擇左側平台，依步驟登入或貼上金鑰。",
        "No reusable sign-in found. Choose a provider on the left for sign-in or API key instructions.",
        "再利用可能なログインが見つかりません。左側のプロバイダを選び、手順に沿って接続してください。",
        "재사용할 수 있는 로그인을 찾지 못했습니다. 왼쪽에서 플랫폼을 선택해 로그인하거나 키를 입력하세요.",
        "Сохранённые входы не найдены. Выберите провайдера слева для входа или ввода ключа.",
        "Keine vorhandene Anmeldung gefunden. Wählen Sie links einen Anbieter aus.",
        "Aucune session réutilisable trouvée. Choisissez un fournisseur à gauche.",
        "No se encontraron sesiones reutilizables. Elige un proveedor a la izquierda.",
        "Nenhum login reutilizável encontrado. Escolha um provedor à esquerda.",
    ]),
    ("此平台尚未内置连接方式。已有独立用量工具时，可在高级设置连接。", [
        "此平台尚未内置连接方式。已有独立用量工具时，可在高级设置连接。",
        "此平台尚未內建連線方式。已有獨立用量工具時，可在進階設定連結。",
        "Connect a custom quota source under Advanced settings for this provider.",
        "このプロバイダは詳細設定からカスタムソースとして接続できます。",
        "이 플랫폼은 고급 설정에서 사용자 지정 할당량 소스로 연결할 수 있습니다.",
        "Для этого провайдера подключите пользовательский источник в расширенных настройках.",
        "Verbinden Sie für diesen Anbieter eine benutzerdefinierte Quelle unter Erweiterte Einstellungen.",
        "Connectez une source personnalisée dans les paramètres avancés pour ce fournisseur.",
        "Conecta una fuente personalizada en Configuración avanzada para este proveedor.",
        "Conecte uma fonte personalizada em Configurações avançadas para este provedor.",
    ]),
    ("此账号已停用。重新启用后会采集新的用量。", [
        "此账号已停用。重新启用后会采集新的用量。", "此帳號已停用。重新啟用後會擷取新的用量。",
        "Enable this account to resume collecting quota.",
        "このアカウントを有効にするとクォータ収集を再開します。",
        "이 계정을 다시 활성화하면 할당량 수집이 재개됩니다.",
        "Включите аккаунт, чтобы возобновить сбор квот.",
        "Aktivieren Sie dieses Konto, um die Erfassung fortzusetzen.",
        "Réactivez ce compte pour reprendre la collecte des quotas.",
        "Vuelve a activar esta cuenta para reanudar la lectura de cuotas.",
        "Ative esta conta para retomar a coleta de cotas.",
    ]),
    ("上游限制了请求频率。采集会按照退避时间恢复。", [
        "上游限制了请求频率。采集会按照退避时间恢复。", "上游限制了請求頻率。擷取會依退避時間自動恢復。",
        "The provider is rate-limiting requests. QuotaMochi will retry after a delay.",
        "プロバイダがリクエストを制限しています。待機後に自動再試行します。",
        "플랫폼에서 요청 속도를 제한하고 있습니다. 대기 후 자동으로 재시도합니다.",
        "Провайдер ограничивает частоту запросов. Повтор после паузы.",
        "Der Anbieter begrenzt Anfragen. Automatischer Neuversuch nach Wartezeit.",
        "Le fournisseur limite les requêtes. Nouvelle tentative après délai.",
        "El proveedor limita las solicitudes. Se reintentará tras una pausa.",
        "O provedor está limitando solicitações. Nova tentativa após pausa.",
    ]),
    ("认证失效或缺少凭据。更新环境变量、登录或密钥后，重新启用账号。", [
        "认证失效或缺少凭据。更新环境变量、登录或密钥后，重新启用账号。",
        "驗證失效或缺少憑證。更新環境變數、登入或金鑰後，重新啟用帳號。",
        "Update the account's sign-in, key, or environment variable, then enable it again.",
        "ログイン・APIキー・環境変数を更新してからアカウントを再有効化してください。",
        "로그인, 키 또는 환경 변수를 업데이트한 후 계정을 다시 활성화하세요.",
        "Обновите вход, ключ или переменную среды, затем снова включите аккаунт.",
        "Aktualisieren Sie Anmeldung, Schlüssel oder Umgebungsvariable und aktivieren Sie das Konto erneut.",
        "Mettez à jour la connexion, la clé ou la variable d'environnement, puis réactivez le compte.",
        "Actualiza el inicio de sesión, la clave o la variable de entorno y vuelve a activar la cuenta.",
        "Atualize o login, a chave ou a variável de ambiente e ative a conta novamente.",
    ]),
    ("上次采样已过期，正在等待更新。", [
        "上次采样已过期，正在等待更新。", "上次取樣已過期，正在等待更新。",
        "The last reading has expired. Waiting for a fresh reading.",
        "前回のデータは期限切れです。最新の取得を待っています。",
        "이전 측정값이 만료되었습니다. 새 측정을 기다리는 중입니다.",
        "Последний замер устарел. Ожидание обновления.",
        "Der letzte Abruf ist abgelaufen. Warte auf neue Daten.",
        "Le dernier relevé a expiré. En attente d'une actualisation.",
        "La última lectura expiró. Esperando una actualización.",
        "A última leitura expirou. Aguardando nova leitura.",
    ]),
    // --- Legacy English fallback mappings for remaining native validation strings ---
    ("无法保存布局设置。", [
        "无法保存布局设置。", "無法儲存版面設定。", "Could not save the layout.",
        "レイアウト設定を保存できませんでした。", "레이아웃 설정을 저장할 수 없습니다.",
        "Не удалось сохранить макет.", "Layout konnte nicht gespeichert werden.",
        "Impossible d'enregistrer la disposition.", "No se pudo guardar el diseño.", "Não foi possível salvar o layout.",
    ]),
    ("此布局版本不受支持。", [
        "此布局版本不受支持。", "此版面版本不受支援。", "Unsupported layout version.",
        "このレイアウトバージョンは未対応です。", "지원되지 않는 레이아웃 버전입니다.",
        "Неподдерживаемая версия макета.", "Nicht unterstützte Layout-Version.",
        "Version de disposition non prise en charge.", "Versión de diseño no compatible.", "Versão de layout incompatível.",
    ]),
    ("总览应含至少一个组件，组件不能重复。", [
        "总览应含至少一个组件，组件不能重复。", "總覽須含至少一個元件且不可重複。",
        "The dashboard needs at least one unique component.",
        "概要には重複しないコンポーネントが1つ以上必要です。",
        "개요에는 중복되지 않는 구성 요소가 하나 이상 필요합니다.",
        "На панели должен быть хотя бы один уникальный компонент.",
        "Das Dashboard benötigt mindestens eine eindeutige Komponente.",
        "Le tableau de bord doit contenir au moins un composant unique.",
        "El panel necesita al menos un componente único.",
        "O painel precisa de pelo menos um componente exclusivo.",
    ]),
    ("悬浮窗尺寸或透明度超出范围。", [
        "悬浮窗尺寸或透明度超出范围。", "懸浮窗尺寸或透明度超出範圍。",
        "Widget size or transparency is out of range.",
        "ウィジェットのサイズまたは不透明度が範囲外です。",
        "위젯 크기 또는 투명도가 범위를 벗어났습니다.",
        "Размер или прозрачность виджета вне допустимого диапазона.",
        "Widget-Größe oder Transparenz außerhalb des gültigen Bereichs.",
        "La taille ou la transparence du widget est hors limites.",
        "El tamaño o la transparencia del widget están fuera de rango.",
        "Tamanho ou transparência do widget fora do intervalo permitido.",
    ]),
    ("悬浮窗账号 ID 无效或重复。", [
        "悬浮窗账号 ID 无效或重复。", "懸浮窗帳號 ID 無效或重複。",
        "Invalid or duplicate widget account ID.",
        "ウィジェットのアカウント ID が無効または重複しています。",
        "위젯 계정 ID가 잘못되었거나 중복되었습니다.",
        "Неверный или повторяющийся ID аккаунта виджета.",
        "Ungültige oder doppelte Widget-Konto-ID.",
        "ID de compte du widget invalide ou en double.",
        "ID de cuenta del widget no válido o duplicado.",
        "ID de conta do widget inválido ou duplicado.",
    ]),
    ("账号颜色的 ID 无效。", [
        "账号颜色的 ID 无效。", "帳號顏色的 ID 無效。", "Invalid account ID for a custom color.",
        "カスタム色のアカウント ID が無効です。", "사용자 지정 색상의 계정 ID가 잘못되었습니다.",
        "Неверный ID аккаунта для пользовательского цвета.", "Ungültige Konto-ID für benutzerdefinierte Farbe.",
        "ID de compte invalide pour la couleur personnalisée.", "ID de cuenta no válido para color personalizado.",
        "ID de conta inválido para cor personalizada.",
    ]),
    ("请选择 PNG 背景图，图像浓度范围为 0–35%。", [
        "请选择 PNG 背景图，图像浓度范围为 0–35%。", "請選擇 PNG 背景圖，影像濃度範圍為 0–35%。",
        "Choose a PNG and set image opacity between 0% and 35%.",
        "PNG 背景画像を選び、不透明度は 0〜35% の範囲で設定してください。",
        "PNG 배경 이미지를 선택하고 불투명도를 0~35%로 설정하세요.",
        "Выберите PNG и задайте непрозрачность от 0% до 35%.",
        "Wählen Sie ein PNG und eine Deckkraft zwischen 0 % und 35 %.",
        "Choisissez un PNG et une opacité entre 0 % et 35 %.",
        "Elige un PNG con opacidad entre 0 % y 35 %.",
        "Escolha um PNG com opacidade entre 0% e 35%.",
    ]),
    ("无法读取布局文件。", [
        "无法读取布局文件。", "無法讀取版面檔案。", "Could not read the layout file.",
        "レイアウトファイルを読み込めませんでした。", "레이아웃 파일을 읽을 수 없습니다.",
        "Не удалось прочитать файл макета.", "Layout-Datei konnte nicht gelesen werden.",
        "Impossible de lire le fichier de disposition.", "No se pudo leer el archivo de diseño.", "Não foi possível ler o arquivo de layout.",
    ]),
    ("布局文件超过 32 KiB。", [
        "布局文件超过 32 KiB。", "版面檔案超過 32 KiB。", "The layout must be 32 KiB or smaller.",
        "レイアウトファイルは 32 KiB 以下にしてください。", "레이아웃 파일은 32 KiB 이하여야 합니다.",
        "Размер файла макета не должен превышать 32 КиБ.", "Die Layout-Datei darf maximal 32 KiB groß sein.",
        "Le fichier de disposition ne doit pas dépasser 32 Kio.", "El archivo de diseño debe medir 32 KiB o menos.",
        "O arquivo de layout deve ter no máximo 32 KiB.",
    ]),
    ("布局背景图需与 JSON 放在同一目录。", [
        "布局背景图需与 JSON 放在同一目录。", "版面背景圖須與 JSON 位於相同目錄。",
        "Place the PNG in the same folder as the layout JSON.",
        "背景 PNG はレイアウト JSON と同じフォルダに配置してください。",
        "배경 PNG를 레이아웃 JSON과 같은 폴더에 두세요.",
        "Поместите PNG в ту же папку, что и JSON-файл макета.",
        "Legen Sie die PNG-Datei im selben Ordner wie die Layout-JSON ab.",
        "Placez le PNG dans le même dossier que le JSON de disposition.",
        "Coloca el PNG en la misma carpeta que el JSON del diseño.",
        "Coloque o PNG na mesma pasta do JSON de layout.",
    ]),
    ("背景图路径无效。", [
        "背景图路径无效。", "背景圖路徑無效。", "Invalid background image path.",
        "背景画像のパスが無効です。", "배경 이미지 경로가 잘못되었습니다.",
        "Неверный путь к фоновому изображению.", "Ungültiger Pfad zum Hintergrundbild.",
        "Chemin d'image d'arrière-plan invalide.", "Ruta de imagen de fondo no válida.", "Caminho de imagem de fundo inválido.",
    ]),
    ("无法读取背景 PNG（文件需小于 8 MiB，且最多 200 万像素）。", [
        "无法读取背景 PNG（文件需小于 8 MiB，且最多 200 万像素）。", "無法讀取背景 PNG（檔案須小於 8 MiB 且最多 200 萬像素）。",
        "Could not read the background PNG. Use an image under 8 MiB and up to 2 million pixels.",
        "背景 PNG を読み込めませんでした（8 MiB 未満・200 万画素以下にしてください）。",
        "배경 PNG를 읽을 수 없습니다(8 MiB 미만, 최대 200만 픽셀).",
        "Не удалось прочитать фоновый PNG (до 8 МиБ и не более 2 млн пикселей).",
        "Hintergrund-PNG konnte nicht gelesen werden (unter 8 MiB, max. 2 Mio. Pixel).",
        "Impossible de lire le PNG d'arrière-plan (moins de 8 Mio et 2 Mpx max).",
        "No se pudo leer el PNG de fondo (menos de 8 MiB y hasta 2 millones de píxeles).",
        "Não foi possível ler o PNG de fundo (menos de 8 MiB e até 2 milhões de pixels).",
    ]),
    ("请先安装或选择 Antigravity CLI。", [
        "请先安装或选择 Antigravity CLI。", "請先安裝或選擇 Antigravity CLI。",
        "Install or choose the Antigravity CLI first.",
        "先に Antigravity CLI をインストールまたは選択してください。",
        "먼저 Antigravity CLI를 설치하거나 선택하세요.",
        "Сначала установите или выберите Antigravity CLI.",
        "Installieren oder wählen Sie zuerst die Antigravity CLI.",
        "Installez ou sélectionnez d'abord Antigravity CLI.",
        "Instala o selecciona primero Antigravity CLI.",
        "Instale ou selecione o Antigravity CLI primeiro.",
    ]),
    ("请先安装 Codex CLI，或在下方选择它的程序文件。", [
        "请先安装 Codex CLI，或在下方选择它的程序文件。", "請先安裝 Codex CLI，或在下方選擇其執行檔。",
        "Install Codex CLI or select its executable below.",
        "Codex CLI をインストールするか、下で実行ファイルを選択してください。",
        "Codex CLI를 설치하거나 아래에서 실행 파일을 선택하세요.",
        "Установите Codex CLI или выберите его исполняемый файл ниже.",
        "Installieren Sie die Codex CLI oder wählen Sie unten die ausführbare Datei.",
        "Installez Codex CLI ou sélectionnez son exécutable ci-dessous.",
        "Instala Codex CLI o selecciona su ejecutable abajo.",
        "Instale o Codex CLI ou selecione o executável abaixo.",
    ]),
    ("请先选择 Codex 登录目录。", [
        "请先选择 Codex 登录目录。", "請先選擇 Codex 登入目錄。", "Choose a Codex sign-in folder first.",
        "先に Codex ログインフォルダを選択してください。", "먼저 Codex 로그인 폴더를 선택하세요.",
        "Сначала выберите папку входа Codex.", "Wählen Sie zuerst einen Codex-Anmeldeordner.",
        "Sélectionnez d'abord un dossier de connexion Codex.", "Elige primero una carpeta de inicio de sesión de Codex.",
        "Escolha primeiro uma pasta de login do Codex.",
    ]),
    ("请选择已有 Codex 登录目录中的 auth.json。", [
        "请选择已有 Codex 登录目录中的 auth.json。", "請選擇已有 Codex 登入目錄中的 auth.json。",
        "Choose auth.json from an existing Codex sign-in folder.",
        "既存の Codex ログインフォルダ内の auth.json を選択してください。",
        "기존 Codex 로그인 폴더의 auth.json을 선택하세요.",
        "Выберите auth.json из существующей папки входа Codex.",
        "Wählen Sie auth.json aus einem vorhandenen Codex-Anmeldeordner.",
        "Choisissez auth.json dans un dossier de connexion Codex existant.",
        "Elige auth.json de una carpeta de sesión de Codex existente.",
        "Escolha auth.json de uma pasta de login do Codex existente.",
    ]),
    ("自定义来源", [
        "自定义来源", "自訂來源", "Custom source", "カスタムソース", "사용자 지정 소스",
        "Свой источник", "Eigene Quelle", "Source personnalisée", "Fuente personalizada", "Fonte personalizada",
    ]),
];

fn lookup(chinese: &str, lang: Language) -> Option<&'static str> {
    if let Some((_, row)) = ENTRIES.iter().find(|(key, _)| *key == chinese) {
        return Some(pick(lang, *row));
    }
    // Secondary English fallback for infrequently triggered form validation errors.
    let en = match chinese {
        "此来源 ID 属于内置平台。请选择其他 ID。" => "This source ID belongs to a built-in provider. Choose a different ID.",
        "请选择文件、接口或命令作为用量来源。" => "Choose a file, endpoint, or command as the quota source.",
        "此标识已保留给 Antigravity。请留空自动生成账号 ID。" => "This ID is reserved for Antigravity. Leave it blank to generate an account ID.",
        "账号 ID/数据源需为小写字母数字及 _/-，别称 1~20 字、名称 1~96 字。" => "Use lowercase letters, digits, underscores, or hyphens for IDs, 1–20 characters for a nickname, and 1–96 for a name.",
        "账号 ID 格式无效。" => "Invalid account ID.",
        "轮询周期需为非负整数秒。" => "Enter a non-negative whole number of seconds for refresh.",
        "缓存有效期 TTL 需为正整数秒。" => "Enter a positive whole number of seconds for cache lifetime.",
        "缓存有效期 TTL 需大于 0 秒。" => "Cache lifetime must be greater than zero.",
        "请填写 CLI 程序的绝对路径。" => "Enter the absolute path to the CLI executable.",
        "找不到所选的 CLI。请选择本机已安装的可执行文件。" => "The CLI was not found. Choose an installed executable.",
        "Base URL 必须使用 https:// 或本机 loopback 地址。" => "The base URL must use HTTPS or a local loopback address.",
        "本机登录必须与提供方匹配。" => "Choose a local sign-in for the selected provider.",
        "请粘贴以 vela_ctrl_ 开头的额度授权密钥。OpenDesign 的 Cloud API 密钥用于调用模型。" => "Paste a usage-enabled Control Key beginning with vela_ctrl_. OpenDesign Cloud API keys authorize model requests.",
        "请先粘贴密钥，再连接账号。" => "Paste a key to connect the account.",
        "无法生成 Windows 凭据目标名。" => "Could not create a Windows credential name.",
        "请填写环境变量名（例如 DEEPSEEK_API_KEY）。" => "Enter the environment variable name, such as DEEPSEEK_API_KEY.",
        "请填写 Codex Profile 目录的绝对路径。" => "Enter the full path to a Codex profile folder.",
        "请填写本地命令的可执行文件绝对路径。" => "Enter the absolute path to the custom executable.",
        "命令参数必须是 JSON 字符串数组。" => "Command arguments must be a JSON array of strings.",
        "请填写提供用量 JSON 的 Web 地址。" => "Enter a URL that returns quota JSON.",
        "请使用干净的用量接口地址。授权信息通过下方环境变量传入。" => "Enter the quota endpoint URL and pass authorization via the environment variable below.",
        "请填写用量 JSON 文件的绝对路径。" => "Enter the full path to the quota JSON file.",
        "请使用 Vela 登录，或粘贴已开通用量权限且以 vela_ctrl_ 开头的额度授权密钥。" => "Use your Vela sign-in or paste a usage-enabled Control Key beginning with vela_ctrl_.",
        "先安装并登录 Antigravity CLI，然后点击「测试连接」。" => "Install and sign in to Antigravity CLI, then choose Test connection.",
        "登录你的 Google 账号，然后回来点击「测试连接」。" => "Sign in to your Google account, then choose Test connection.",
        "当前 CLI 未提供可读取的额度数据。请更新 Antigravity CLI，再测试连接。" => "Update Antigravity CLI, then test the connection again.",
        "当前账号暂未返回可查看的额度。可在 Antigravity 的 /usage 中确认。" => "This account returned no quotas. Check /usage in Antigravity.",
        "读取用量需要几秒。也可以点击「测试连接」重试。" => "The first reading may take a few seconds. Choose Test connection to retry.",
        "当前账号没有对应套餐的用量查询权限。" => "This account lacks usage permissions for the plan.",
        "DeepSeek 账户余额不足。" => "The DeepSeek account has insufficient balance.",
        "请选择有效且未被其他账号使用的 Codex 独立目录。" => "Choose an existing Codex profile folder that is unused by other accounts.",
        "账号已显示在列表中。要连接其他账号，请选择平台或自定义来源。" => "Accounts are shown in the list. Choose a provider or custom source to connect another account.",
        "Antigravity 的本机账号 ID 已被使用，请在高级设置中更换现有账号的 ID。" => "Antigravity's local account ID is in use. Change the existing ID under Advanced settings.",
        "请先安装或选择 Antigravity CLI，再登录 Google 账号。" => "Install or choose the Antigravity CLI, then sign in with Google.",
        "无法打开 GitHub 项目页。" => "Could not open the GitHub repository.",
        "无法打开帮助网页。" => "Could not open the help page.",
        "无法打开默认浏览器，可从 GitHub 仓库进入发布页。" => "Could not open the browser. Open Releases from the GitHub repository.",
        _ => return None,
    };
    Some(en)
}

pub fn no_window(window: &str) -> String {
    match current() {
        Language::ZhCn => std::format!("无 {window}"),
        Language::ZhTw => std::format!("無 {window}"),
        Language::En => std::format!("No {window}"),
        Language::Ja => std::format!("{window} なし"),
        Language::Ko => std::format!("{window} 없음"),
        Language::Ru => std::format!("Нет {window}"),
        Language::De => std::format!("Kein {window}"),
        Language::Fr => std::format!("Aucun {window}"),
        Language::Es => std::format!("Sin {window}"),
        Language::PtBr => std::format!("Sem {window}"),
    }
}

pub fn cached_ago(ago: &str) -> String {
    let prefix = tr("缓存");
    std::format!("{prefix} · {ago}")
}

pub fn stale_ago(ago: &str) -> String {
    let prefix = pick(
        current(),
        [
            "数据过期", "資料過期", "Stale", "期限切れ", "만료됨",
            "Устарело", "Veraltet", "Expiré", "Caducado", "Expirado",
        ],
    );
    std::format!("{prefix} · {ago}")
}

pub fn approx_left(approx: &str, left: &str) -> String {
    match current() {
        Language::ZhCn => std::format!("{approx}{left} 用尽"),
        Language::ZhTw => std::format!("{approx}{left} 用盡"),
        Language::En => std::format!("{approx}{left} left"),
        Language::Ja => std::format!("残り{approx}{left}"),
        Language::Ko => std::format!("{approx}{left} 남음"),
        Language::Ru => std::format!("{approx}{left} ост."),
        Language::De => std::format!("{approx}{left} übrig"),
        Language::Fr => std::format!("{approx}{left} rest."),
        Language::Es => std::format!("{approx}{left} rest."),
        Language::PtBr => std::format!("{approx}{left} rest."),
    }
}

pub fn deficit_forecast(span: &str) -> String {
    match current() {
        Language::ZhCn => std::format!("按最近采样速度，约 {span} 用完"),
        Language::ZhTw => std::format!("依目前取樣速度，約 {span} 用盡"),
        Language::En => std::format!("At the recent rate, estimated to run out in {span}"),
        Language::Ja => std::format!("現在のペースでは約 {span} で枯渇する見込みです"),
        Language::Ko => std::format!("최근 속도 기준 약 {span} 후 소진 예상"),
        Language::Ru => std::format!("При текущем темпе квота иссякнет примерно через {span}"),
        Language::De => std::format!("Bei aktuellem Tempo voraussichtlich in {span} erschöpft"),
        Language::Fr => std::format!("Au rythme actuel, épuisement estimé dans {span}"),
        Language::Es => std::format!("Al ritmo actual, se agotará en aprox. {span}"),
        Language::PtBr => std::format!("No ritmo atual, previsão de esgotar em {span}"),
    }
}

pub fn localized_req_unit(value: String) -> String {
    if let Some(requests) = value.strip_suffix(" 次") {
        let unit = pick(
            current(),
            ["次", "次", "req", "回", "회", "запр.", "Anfr.", "req.", "sol.", "req."],
        );
        return std::format!("{requests} {unit}");
    }
    value
}

pub fn check_failed_code(code: &str) -> String {
    match current() {
        Language::ZhCn => std::format!("采集异常（{code}）。"),
        Language::ZhTw => std::format!("擷取異常（{code}）。"),
        Language::En => std::format!("Quota check failed ({code})."),
        Language::Ja => std::format!("クォータ取得エラー（{code}）。"),
        Language::Ko => std::format!("할당량 확인 실패({code})."),
        Language::Ru => std::format!("Ошибка проверки квоты ({code})."),
        Language::De => std::format!("Kontingentprüfung fehlgeschlagen ({code})."),
        Language::Fr => std::format!("Échec de vérification du quota ({code})."),
        Language::Es => std::format!("Error al consultar la cuota ({code})."),
        Language::PtBr => std::format!("Falha ao verificar a cota ({code})."),
    }
}

pub fn account_label<'a>(id: &str, label: &'a str) -> &'a str {
    match (id, label) {
        ("codex-local", "本机 Codex") | ("opencode-go-local", "本机 OpenCode Go") => tr(label),
        _ => label,
    }
}

pub fn account_name(snapshot: &quota_core::QuotaSnapshot) -> &str {
    let account = &snapshot.account;
    if snapshot.source == quota_core::Source::Mock {
        tr(&account.name)
    } else {
        account_label(&account.id, &account.name)
    }
}

macro_rules! localized_format {
    ($zh:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::i18n::english() {
            format!($en $(, $arg)*)
        } else {
            format!($zh $(, $arg)*)
        }
    };
}

pub(crate) use localized_format as format;

#[cfg(test)]
mod tests {
    use super::*;

    fn has_cjk(text: &str) -> bool {
        text.chars().any(|c| {
            matches!(
                c as u32,
                0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF
            )
        })
    }

    fn has_han_or_kana(text: &str) -> bool {
        text.chars().any(|c| {
            matches!(
                c as u32,
                0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF
            )
        })
    }

    #[test]
    fn all_10_languages_are_populated_with_zero_cjk_leaks_and_clean_en_fallback() {
        let prev = current();
        for &(key, row) in ENTRIES {
            for lang in Language::ALL {
                let translated = tr_lang(key, lang);
                assert!(
                    !translated.trim().is_empty(),
                    "empty translation for {key:?} in {lang:?}"
                );
                assert_eq!(translated, row[usize::from(lang.to_u8())]);
                if matches!(
                    lang,
                    Language::En
                        | Language::Ru
                        | Language::De
                        | Language::Fr
                        | Language::Es
                        | Language::PtBr
                ) {
                    assert!(
                        !has_cjk(translated),
                        "CJK leak in {lang:?} for {key:?}: {translated:?}"
                    );
                }
                if lang == Language::Ko {
                    assert!(
                        !has_han_or_kana(translated),
                        "Han/Kana leak in Ko for {key:?}: {translated:?}"
                    );
                }
            }
        }

        // Unmapped text(zh, en) falls back to English for every non-ZhCn locale (zero CJK leak).
        for lang in Language::ALL {
            set(lang);
            let out = text("未收录测试词条", "Unmapped test phrase");
            if lang == Language::ZhCn {
                assert_eq!(out, "未收录测试词条");
            } else {
                assert_eq!(out, "Unmapped test phrase");
            }
            let nw = no_window("5h");
            let ca = cached_ago("3m");
            let sa = stale_ago("12m");
            let al = approx_left("≈", "2h");
            let df = deficit_forecast("45m");
            let cf = check_failed_code("timeout");
            let req = localized_req_unit("12 次".into());
            if matches!(
                lang,
                Language::En
                    | Language::Ru
                    | Language::De
                    | Language::Fr
                    | Language::Es
                    | Language::PtBr
            ) {
                for s in [&nw, &ca, &sa, &al, &df, &cf, &req] {
                    assert!(!has_cjk(s), "CJK leak in helper for {lang:?}: {s:?}");
                }
            }
        }
        set(prev);
    }
}
