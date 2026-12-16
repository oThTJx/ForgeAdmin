//! Built-in provider catalog (non-secret metadata for Admin UI).

use serde_json::{json, Value};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldSpec {
    pub key: &'static str,
    pub label_zh: &'static str,
    pub label_en: &'static str,
    /// UI control hint: text, email, url, password, number, select, switch, textarea.
    pub control: &'static str,
    pub required: bool,
    pub secret: bool,
    /// Span the full settings grid row (Admin two-column layout).
    pub wide: bool,
    pub options: &'static [&'static str],
    pub placeholder_zh: &'static str,
    pub placeholder_en: &'static str,
    pub help_zh: &'static str,
    pub help_en: &'static str,
    pub default_value: Option<&'static str>,
    pub visible_when: Option<(&'static str, &'static str)>,
    pub required_when: Option<(&'static str, &'static str)>,
}

impl FieldSpec {
    const fn text(
        key: &'static str,
        label_zh: &'static str,
        label_en: &'static str,
        required: bool,
    ) -> Self {
        Self {
            key,
            label_zh,
            label_en,
            control: "text",
            required,
            secret: false,
            wide: false,
            options: &[],
            placeholder_zh: "",
            placeholder_en: "",
            help_zh: "",
            help_en: "",
            default_value: None,
            visible_when: None,
            required_when: None,
        }
    }

    const fn secret(
        key: &'static str,
        label_zh: &'static str,
        label_en: &'static str,
        required: bool,
    ) -> Self {
        Self {
            control: "password",
            secret: true,
            ..Self::text(key, label_zh, label_en, required)
        }
    }

    const fn control(mut self, control: &'static str) -> Self {
        self.control = control;
        self
    }

    const fn options(mut self, options: &'static [&'static str]) -> Self {
        self.options = options;
        self
    }

    const fn placeholder(mut self, zh: &'static str, en: &'static str) -> Self {
        self.placeholder_zh = zh;
        self.placeholder_en = en;
        self
    }

    const fn help(mut self, zh: &'static str, en: &'static str) -> Self {
        self.help_zh = zh;
        self.help_en = en;
        self
    }

    const fn default(mut self, value: &'static str) -> Self {
        self.default_value = Some(value);
        self
    }

    const fn visible_when(mut self, key: &'static str, equals: &'static str) -> Self {
        self.visible_when = Some((key, equals));
        self
    }

    const fn required_when(mut self, key: &'static str, equals: &'static str) -> Self {
        self.required_when = Some((key, equals));
        self
    }
}

#[derive(Debug, Clone)]
pub struct ProviderDef {
    pub provider_key: &'static str,
    pub kind: &'static str,
    pub title_zh: &'static str,
    pub title_en: &'static str,
    pub description_zh: &'static str,
    pub description_en: &'static str,
    /// How the Admin "test" action proves the provider:
    /// delivery sends a real message, connectivity performs an I/O probe,
    /// validation only checks required material and cannot claim connectivity.
    pub probe_mode: &'static str,
    pub fields: &'static [FieldSpec],
}

impl ProviderDef {
    pub fn config_fields(&self) -> Vec<&'static str> {
        self.fields
            .iter()
            .filter(|field| !field.secret)
            .map(|field| field.key)
            .collect()
    }

    pub fn secret_fields(&self) -> Vec<&'static str> {
        self.fields
            .iter()
            .filter(|field| field.secret)
            .map(|field| field.key)
            .collect()
    }
}

const SMTP_FIELDS: &[FieldSpec] = &[
    FieldSpec::text("host", "SMTP 服务器", "SMTP host", true)
        .placeholder("smtp.example.com", "smtp.example.com")
        .help(
            "邮件服务器主机名或 IP 地址。",
            "Mail server hostname or IP address.",
        ),
    FieldSpec::text("port", "端口", "Port", true)
        .control("number")
        .default("587")
        .help(
            "STARTTLS 常用 587，SSL 常用 465。",
            "STARTTLS usually uses 587; SSL usually uses 465.",
        ),
    FieldSpec::text("username", "登录用户名", "Username", false),
    FieldSpec::secret("password", "登录密码", "Password", false).help(
        "仅可写入。留空保留现有密码，输入后立即轮换。",
        "Write-only. Leave blank to keep the current password.",
    ),
    FieldSpec::text("tls", "加密方式", "TLS mode", true)
        .control("select")
        .options(&["starttls", "ssl"])
        .default("starttls"),
    FieldSpec::text("from", "发件人地址", "From address", true)
        .control("email")
        .placeholder("noreply@example.com", "noreply@example.com")
        .help(
            "必须与 SMTP 服务商的发件人策略一致。",
            "Must match the SMTP provider sender policy.",
        ),
    FieldSpec::text("from_name", "发件人显示名", "From display name", false).help(
        "邮件 From 头的显示名；vault 值优先于 FORGE_SMTP_FROM_NAME。",
        "Display name on the From header; vault value overrides FORGE_SMTP_FROM_NAME.",
    ),
    FieldSpec::text(
        "connection_timeout_seconds",
        "连接超时（秒）",
        "Connect timeout (seconds)",
        false,
    )
    .control("number")
    .default("10")
    .help(
        "建立 SMTP 连接的最长等待时间。",
        "Maximum time to establish the SMTP connection.",
    ),
    FieldSpec::text(
        "timeout_seconds",
        "请求超时（秒）",
        "Request timeout (seconds)",
        false,
    )
    .control("number")
    .default("20")
    .help(
        "单次 SMTP 投递的最长等待时间。",
        "Maximum time for one SMTP send.",
    ),
    FieldSpec::text("reply_to", "Reply-To", "Reply-To", false).control("email"),
];

const S3_FIELDS: &[FieldSpec] = &[
    FieldSpec::text("bucket", "存储桶", "Bucket", true),
    FieldSpec::text("region", "区域", "Region", true)
        .placeholder("us-east-1", "us-east-1")
        .default("us-east-1"),
    FieldSpec::text("endpoint", "服务端点", "Endpoint", false)
        .control("url")
        .placeholder("https://s3.example.com", "https://s3.example.com")
        .help(
            "兼容 S3 的服务填写自定义端点；AWS 原生服务可留空。",
            "Optional custom endpoint for S3-compatible services.",
        ),
    FieldSpec::text("public_endpoint", "浏览器端点", "Public endpoint", false)
        .control("url")
        .placeholder("https://cdn.example.com", "https://cdn.example.com")
        .help(
            "浏览器可达的预签名端点；与内网 endpoint 不同时填写。",
            "Browser-reachable endpoint for presigned uploads when it differs from endpoint.",
        ),
    FieldSpec::text("direct_upload", "浏览器直传", "Direct upload", false)
        .control("switch")
        .default("false")
        .help(
            "开启后浏览器直传对象存储；需先配置桶 CORS。",
            "When enabled, browsers upload directly to object storage; configure bucket CORS first.",
        ),
    FieldSpec::text("addressing_style", "寻址方式", "Addressing style", true)
        .control("select")
        .options(&["path", "virtual_host"])
        .default("path")
        .help(
            "MinIO 通常使用 path；阿里云 OSS 等常要求 virtual_host。",
            "MinIO commonly uses path; OSS-style providers often require virtual_host.",
        ),
    FieldSpec::text("prefix", "对象前缀", "Object prefix", false)
        .default("objects")
        .help(
            "上传对象统一使用的目录前缀。",
            "Directory prefix applied to uploaded objects.",
        ),
    FieldSpec::text("allow_http", "允许 HTTP", "Allow HTTP", false)
        .control("switch")
        .default("false")
        .help(
            "仅在本机 MinIO 等受控环境启用。",
            "Enable only for controlled endpoints such as local MinIO.",
        ),
    FieldSpec::text("credential_mode", "凭据来源", "Credential mode", true)
        .control("select")
        .options(&["ambient", "static", "assume_role"])
        .default("ambient")
        .help(
            "ambient 使用环境、profile 或 IAM role；也支持静态密钥和角色扮演。",
            "Ambient uses env, profile, or IAM roles; static keys and role assumption are also supported.",
        ),
    FieldSpec::text("access_key_id", "Access Key ID", "Access key ID", false)
        .visible_when("credential_mode", "static")
        .required_when("credential_mode", "static"),
    FieldSpec::secret(
        "secret_access_key",
        "Secret Access Key",
        "Secret access key",
        false,
    )
    .visible_when("credential_mode", "static")
    .required_when("credential_mode", "static"),
    FieldSpec::secret("session_token", "Session Token", "Session token", false)
        .visible_when("credential_mode", "static"),
    FieldSpec::text("role_arn", "Role ARN", "Role ARN", false)
        .visible_when("credential_mode", "assume_role")
        .required_when("credential_mode", "assume_role"),
    FieldSpec::secret("external_id", "External ID", "External ID", false)
        .visible_when("credential_mode", "assume_role"),
];

const ALIYUN_SMS_FIELDS: &[FieldSpec] = &[
    FieldSpec::text("access_key_id", "Access Key ID", "Access key ID", true),
    FieldSpec::secret(
        "access_key_secret",
        "Access Key Secret",
        "Access key secret",
        true,
    ),
    FieldSpec::text("sign_name", "短信签名", "SMS signature", true).help(
        "必须已在阿里云控制台审核通过。",
        "Must be approved in the Aliyun console.",
    ),
    FieldSpec::text("region", "区域", "Region", false).default("cn-hangzhou"),
    FieldSpec::text(
        "template_code",
        "验证码模板 Code",
        "Verification template code",
        true,
    )
    .placeholder("SMS_123456", "SMS_123456")
    .help(
        "验证码默认模板；营销/广播短信映射在消息模板（messaging.templates）中配置。",
        "Default verification template; marketing/broadcast SMS mappings live in messaging.templates.",
    ),
    FieldSpec::text(
        "template_param_key",
        "验证码参数名",
        "Code parameter key",
        false,
    )
    .default("code")
    .help(
        "验证码模板变量名（例如 code）；广播参数顺序由消息模板 sms_mapping.param_keys 决定。",
        "Verification template variable (e.g. code); broadcast param order comes from messaging sms_mapping.param_keys.",
    ),
];

const TENCENT_SMS_FIELDS: &[FieldSpec] = &[
    FieldSpec::text("secret_id", "SecretId", "SecretId", true),
    FieldSpec::secret("secret_key", "SecretKey", "SecretKey", true),
    FieldSpec::text("sdk_app_id", "短信应用 ID", "SMS app ID", true),
    FieldSpec::text("sign_name", "短信签名", "SMS signature", true),
    FieldSpec::text("region", "区域", "Region", false).default("ap-guangzhou"),
    FieldSpec::text(
        "template_id",
        "验证码模板 ID",
        "Verification template ID",
        true,
    )
    .placeholder("1234567", "1234567")
    .help(
        "验证码默认模板；营销/广播短信映射在消息模板（messaging.templates）中配置。",
        "Default verification template; marketing/broadcast SMS mappings live in messaging.templates.",
    ),
    FieldSpec::text(
        "template_param_index",
        "验证码参数位置",
        "Code parameter index",
        false,
    )
    .control("number")
    .default("0")
    .help(
        "验证码在 TemplateParamSet 中的从 0 开始的位置；广播参数由消息模板 sms_mapping 决定。",
        "Zero-based verification-code index in TemplateParamSet; broadcast params come from messaging sms_mapping.",
    ),
];

const WECHAT_OA_FIELDS: &[FieldSpec] = &[
    FieldSpec::text("app_id", "AppID", "AppID", true),
    FieldSpec::secret("app_secret", "AppSecret", "AppSecret", true),
    FieldSpec::secret("token", "服务器 Token", "Server token", false),
    FieldSpec::secret("aes_key", "消息加密 Key", "Message encryption key", false),
];

const WECHAT_MNP_FIELDS: &[FieldSpec] = &[
    FieldSpec::text("app_id", "AppID", "AppID", true),
    FieldSpec::secret("app_secret", "AppSecret", "AppSecret", true),
];

const WECHAT_OPEN_FIELDS: &[FieldSpec] = &[
    FieldSpec::text("app_id", "AppID", "AppID", true),
    FieldSpec::secret("app_secret", "AppSecret", "AppSecret", true),
];

const OIDC_FIELDS: &[FieldSpec] = &[
    FieldSpec::text("issuer", "Issuer", "Issuer", true).control("url"),
    FieldSpec::text("client_id", "Client ID", "Client ID", true),
    FieldSpec::secret("client_secret", "Client Secret", "Client secret", true),
    FieldSpec::text("redirect_uri", "回调地址", "Redirect URI", true).control("url"),
    FieldSpec::text("audience", "Audience", "Audience", false),
    FieldSpec::text("label", "登录按钮名称", "Login label", false),
];

pub fn catalog() -> &'static [ProviderDef] {
    &[
        ProviderDef {
            provider_key: "smtp",
            kind: "email",
            title_zh: "SMTP 邮件",
            title_en: "SMTP email",
            description_zh: "用于系统通知、验证码和业务邮件投递。",
            description_en:
                "Delivers system notifications, verification codes, and business email.",
            probe_mode: "delivery",
            fields: SMTP_FIELDS,
        },
        ProviderDef {
            provider_key: "local",
            kind: "storage",
            title_zh: "本地磁盘",
            title_en: "Local filesystem",
            description_zh: "使用部署配置的本地目录保存文件，是默认存储后端。",
            description_en:
                "Stores files under the deployment-owned directory and is the default backend.",
            probe_mode: "connectivity",
            fields: &[],
        },
        ProviderDef {
            provider_key: "s3",
            kind: "storage",
            title_zh: "S3 / OSS 兼容存储",
            title_en: "S3-compatible storage",
            description_zh: "用于业务附件、导入文件和导出文件的对象存储。",
            description_en: "Object storage for attachments, imports, and exports.",
            probe_mode: "connectivity",
            fields: S3_FIELDS,
        },
        ProviderDef {
            provider_key: "aliyun_sms",
            kind: "sms",
            title_zh: "阿里云短信",
            title_en: "Aliyun SMS",
            description_zh: "通过已审核的签名和模板发送验证码短信。",
            description_en:
                "Sends verification-code SMS through approved signatures and templates.",
            probe_mode: "delivery",
            fields: ALIYUN_SMS_FIELDS,
        },
        ProviderDef {
            provider_key: "tencent_sms",
            kind: "sms",
            title_zh: "腾讯云短信",
            title_en: "Tencent SMS",
            description_zh: "通过腾讯云短信应用发送验证码短信。",
            description_en: "Sends verification-code SMS through a Tencent Cloud SMS application.",
            probe_mode: "delivery",
            fields: TENCENT_SMS_FIELDS,
        },
        ProviderDef {
            provider_key: "wechat_oa",
            kind: "channel",
            title_zh: "微信公众号",
            title_en: "WeChat Official Account",
            description_zh: "公众号授权、模板消息和渠道身份关联。",
            description_en: "Official Account OAuth, messages, and channel identity linking.",
            probe_mode: "validation",
            fields: WECHAT_OA_FIELDS,
        },
        ProviderDef {
            provider_key: "wechat_mnp",
            kind: "channel",
            title_zh: "微信小程序",
            title_en: "WeChat Mini Program",
            description_zh: "小程序登录与用户身份关联。",
            description_en: "Mini Program sign-in and user identity linking.",
            probe_mode: "validation",
            fields: WECHAT_MNP_FIELDS,
        },
        ProviderDef {
            provider_key: "wechat_open",
            kind: "channel",
            title_zh: "微信开放平台",
            title_en: "WeChat Open Platform",
            description_zh: "开放平台 UnionID 与多应用身份统一。",
            description_en: "Open Platform UnionID and multi-application identity.",
            probe_mode: "validation",
            fields: WECHAT_OPEN_FIELDS,
        },
        ProviderDef {
            provider_key: "oidc",
            kind: "auth",
            title_zh: "OIDC / 三方登录",
            title_en: "OIDC / social login",
            description_zh: "通过标准 OIDC 接入企业身份提供方。",
            description_en: "Connects an enterprise identity provider through standard OIDC.",
            probe_mode: "validation",
            fields: OIDC_FIELDS,
        },
        // AI model providers live in forge.module.ai — not integrations catalog.
        // Payment configuration lives in forge.module.payment through application,
        // merchant, binding, and method records — not flat provider cards.
    ]
}

pub fn catalog_json() -> Value {
    json!(catalog()
        .iter()
        .map(|p| json!({
            "provider_key": p.provider_key,
            "kind": p.kind,
            "title": { "zh-CN": p.title_zh, "en-US": p.title_en },
            "description": { "zh-CN": p.description_zh, "en-US": p.description_en },
            "probe_mode": p.probe_mode,
            "secret_fields": p.secret_fields(),
            "config_fields": p.config_fields(),
            "fields": p.fields.iter().map(field_json).collect::<Vec<_>>(),
        }))
        .collect::<Vec<_>>())
}

pub fn field_json(field: &FieldSpec) -> Value {
    json!({
        "key": field.key,
        "label": { "zh-CN": field.label_zh, "en-US": field.label_en },
        "control": field.control,
        "required": field.required,
        "secret": field.secret,
        "wide": field.wide || field.control == "textarea",
        "options": field.options,
        "placeholder": {
            "zh-CN": field.placeholder_zh,
            "en-US": field.placeholder_en,
        },
        "help": { "zh-CN": field.help_zh, "en-US": field.help_en },
        "default_value": field.default_value,
            "visible_when": field.visible_when.map(|(key, equals)| json!({
                "key": key,
                "equals": equals,
            })),
            "required_when": field.required_when.map(|(key, equals)| json!({
                "key": key,
                "equals": equals,
            })),
    })
}

pub fn find(provider_key: &str) -> Option<&'static ProviderDef> {
    catalog().iter().find(|p| p.provider_key == provider_key)
}
