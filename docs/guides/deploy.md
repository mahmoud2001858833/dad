# كيف أنشر موقعي على الإنترنت؟

موقعك يعمل على جهازك. ليراه الناس يحتاج جهازاً لا ينام، واسماً، واتصالاً مشفّراً (https).

المثال هنا [موقع وصفات](../../examples/وصفات) كامل: حسابات، وصور، وبحث، وتعليقات لحظية. جرّبه أولاً على جهازك:

```bash
cd examples/وصفات
dad run --watch موقع.dad
```

ثم افتح `http://127.0.0.1:8000/`.

## ما تحتاجه

- **خادم**: جهاز لينكس تستأجره شهرياً، وله عنوان ثابت. أصغر حجم يكفي للبداية، لكن بناء ضاد نفسها يحتاج نحو ٤ جيجابايت من الذاكرة.
- **اسم**: مثل `example.com`. في إعدادات الاسم أضف سجل `A` فيه عنوان خادمك.
- **منفذان مفتوحان** في جدار الحماية: ٨٠ و٤٤٣.

ولا تستأجر استضافة «ملفات فقط»: موقعك برنامج يعمل، لا صفحات ثابتة.

## الإعدادات خارج الشيفرة

ما يختلف بين جهازك والخادم لا يُكتب في الشيفرة، بل في متغيرات بيئة. الموقع المثال يقرأ أربعة:

```dad
من نظام استورد متغير_بيئة

اطبع(متغير_بيئة("PORT"، "8000"))
اطبع(متغير_بيئة("HTTPS"، "") == "1")
```

```output
8000
خطأ
```

| المتغير | على جهازك | على الخادم |
|---|---|---|
| `PORT` | 8000 | 8000 |
| `HOST` | 127.0.0.1، لا يراه غيرك | 0.0.0.0 داخل حاوية Docker وحدها |
| `DATA_DIR` | `محفوظات` | مجلد لا يُمسح مع التحديث |
| `HTTPS` | فارغ | 1: الكوكيز مشفّرة دائماً، وعنوان الزائر يأتي من الوسيط |

`HTTPS=1` بلا وسيط أمام الموقع خطأ: لن يستطيع أحد الدخول، ويكتب كل زائر عنوانه كما يشاء.

## الطريق الأول: Docker

ثلاثة ملفات في مجلد المثال:

- [Dockerfile](../../examples/وصفات/Dockerfile) يبني `dad`، ثم يضع معه ملفات موقعك.
- [compose.yml](../../examples/وصفات/compose.yml) يشغّل الموقع، وأمامه Caddy.
- [Caddyfile](../../examples/وصفات/Caddyfile) إعداد Caddy: يجلب شهادة https ويجددها وحده.

على الخادم، بعد [تثبيت Docker](https://docs.docker.com/engine/install/) ونسخ المستودع:

```bash
cd examples/وصفات
DOMAIN=example.com docker compose up -d --build
```

البناء الأول يأخذ دقائق. ثم افتح `https://example.com`. وإن لم يعمل فالسبب مكتوب هنا:

```bash
DOMAIN=example.com docker compose logs
```

لموقعك أنت: انسخ الملفات الثلاثة و`.dockerignore` إلى مجلده، وغيّر سطر `source` في `compose.yml` إلى رابط المستودع المكتوب فوقه، و`name` إلى اسم لموقعك بحروف إنجليزية، واسم الملف `موقع.dad` في `Dockerfile` إن كان مختلفاً. و`HEALTHCHECK` تسأل المسار `/health`، فأضفه إلى موقعك كما في المثال.

بعد كل تعديل أعد أمر `up` نفسه. ينقطع الموقع ثانية أو ثانيتين، والبيانات تبقى لأنها في مكان وحدها (`data`).

## الطريق الثاني: بلا Docker

ضع `dad` في `/usr/local/bin`، وموقعك في `/srv/site`، ثم اكتب هذا في `/etc/systemd/system/site.service`:

```text
[Unit]
Description=My site
After=network.target

[Service]
WorkingDirectory=/srv/site
ExecStart=/usr/local/bin/dad موقع.dad
Environment=HTTPS=1 PORT=8000 DATA_DIR=/var/lib/site
DynamicUser=yes
StateDirectory=site
KillSignal=SIGINT
SuccessExitStatus=130
Restart=always

[Install]
WantedBy=multi-user.target
```

```bash
sudo systemctl enable --now site
```

يعمل الموقع بمستخدم لا يملك شيئاً غير مجلد البيانات، ويعود وحده بعد إعادة تشغيل الجهاز. وما يطبعه في `journalctl -u site`.

ثم [ثبّت Caddy](https://caddyserver.com/docs/install)، واكتب في `/etc/caddy/Caddyfile`:

```text
example.com {
	reverse_proxy 127.0.0.1:8000
}
```

```bash
sudo systemctl reload caddy
```

`HOST` هنا لا تُذكر، فيبقى الموقع على `127.0.0.1` ولا يصل إليه أحد إلا عبر Caddy.

## النسخ الاحتياطي

خادمك قد يضيع في أي يوم. كل ما لا يعوَّض في `DATA_DIR`: القاعدة والصور. أوقف الموقع لحظة، وانسخ المجلد كله، ثم شغّله:

```bash
DOMAIN=example.com docker compose stop site
```

```bash
docker run --rm -v recipes_data:/data:ro -v "$PWD":/copy debian:trixie-slim tar czf /copy/backup.tgz -C /data .
```

```bash
DOMAIN=example.com docker compose start site
```

`recipes` هو `name` في `compose.yml`، فغيّره في الأمر إن غيّرته هناك. ثم انقل `backup.tgz` إلى جهاز آخر: نسخة على الخادم نفسه تضيع معه. وجرّب مرة أن تفتحها، فنسخة لم تُجرَّب ليست نسخة.

## قبل أن تعطي الرابط لأحد

- `dad test` و`dad lint` بلا ملاحظات.
- شغّلته بـ `dad موقع.dad`، لا بـ `--watch`.
- سجّل حساباً، وادخل واخرج، من الهاتف أيضاً.
- افتح برابط مباشر صفحة تعديل يملكها غيرك: يجب أن تُرفض.
- اكتب `<b>` في كل خانة: يجب أن تظهر حروفاً.
- نسخة احتياطية جربت فتحها.
- كلمات السر ومفاتيح الخدمات في متغيرات البيئة، لا في الشيفرة ولا في git.

## حين يكثر الزوار

برنامج واحد وقاعدة واحدة على جهاز واحد تكفي مواقع كثيرة. لا تشغّل نسختين من الموقع معاً: القنوات وحد المحاولات في ذاكرة البرنامج، فلا ترى نسخة ما في الأخرى.
