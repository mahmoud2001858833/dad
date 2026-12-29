//! مجموعة التعليمات.

/// ما يعنيه معامل التعليمة.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operand {
    None,
    /// رقم في الثوابت.
    Const,
    /// خانة متغير محلي.
    Local,
    /// رقم متغير ملتقط.
    Upvalue,
    /// خانة في متغيرات الوحدة.
    Global,
    /// رقم اسم مدمج.
    Builtin,
    /// رقم في الأسماء.
    Name,
    /// عدد القيم على المكدس.
    Count,
    /// بُعد القيمة المقصودة تحت القمة.
    Distance,
    /// بايتات تُضاف إلى عنوان التعليمة التالية.
    Forward,
    /// بايتات تُطرح من عنوان التعليمة التالية.
    Back,
    /// رقم دالة داخلية.
    Function,
    /// رقم صنف.
    Class,
    /// رقم مكان استدعاء.
    Site,
    /// رقم جملة استيراد.
    Import,
    /// رقم اسم مستورد.
    ImportName,
    /// رقم في [`crate::Failure`].
    Failure,
    /// رقم في [`crate::Pause`].
    Pause,
    /// النصف الأعلى من معامل التعليمة التالية.
    High,
}

macro_rules! ops {
    ($($(#[$doc:meta])* $name:ident $text:literal $operand:ident;)*
     === $($(#[$inner_doc:meta])* $inner:ident;)*) => {
        /// تأثير كل تعليمة على المكدس مكتوب بجانبها: `قبل ← بعد`، والقمة على اليسار.
        #[repr(u8)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Op { $($(#[$doc])* $name,)* $($(#[$inner_doc])* $inner),* }

        impl Op {
            /// ما قد يرد في ملف شيفرة. التعليمات الداخلية ليست منها، فلا يقرؤها أحد من بايت.
            pub const ALL: &'static [Op] = &[$(Op::$name),*];

            pub fn text(self) -> &'static str {
                match self { $(Op::$name => $text,)* $(Op::$inner => stringify!($inner)),* }
            }

            pub fn operand(self) -> Operand {
                match self { $(Op::$name => Operand::$operand,)* $(Op::$inner => Operand::None),* }
            }
        }
    };
}

ops! {
    // ───── الثوابت والمتغيرات ─────
    /// `← قيمة`
    LoadConst "LOAD_CONST" Const;
    /// `← عدم`
    LoadNull "LOAD_NULL" None;
    /// `← صح`
    LoadTrue "LOAD_TRUE" None;
    /// `← خطأ`
    LoadFalse "LOAD_FALSE" None;
    /// `← (بلا قيمة)`: علامة الخانة الفارغة، لا يراها البرنامج.
    LoadUnset "LOAD_UNSET" None;
    /// `← قيمة`. خطأ إن كانت الخانة فارغة، وكذلك أخواتها.
    LoadLocal "LOAD_LOCAL" Local;
    /// `قيمة ←`
    StoreLocal "STORE_LOCAL" Local;
    /// `← قيمة` بلا فحص، لمعرفة هل أُعطي المعامل.
    LoadParam "LOAD_PARAM" Local;
    /// `← قيمة`
    LoadUpvalue "LOAD_UPVALUE" Upvalue;
    /// `قيمة ←`
    StoreUpvalue "STORE_UPVALUE" Upvalue;
    /// `← قيمة`
    LoadGlobal "LOAD_GLOBAL" Global;
    /// `قيمة ←`
    StoreGlobal "STORE_GLOBAL" Global;
    /// `← قيمة`
    LoadBuiltin "LOAD_BUILTIN" Builtin;
    /// `← منطقي`: قيمة `__رئيسي__`
    LoadIsMain "LOAD_IS_MAIN" None;
    /// يغلق المتغيرات الملتقطة من هذه الخانة فما بعدها، ويفرغ الخانات.
    CloseUpvalue "CLOSE_UPVALUE" Local;
    /// يفرغ الخانات من هذه فما بعدها.
    ClearLocals "CLEAR_LOCALS" Local;

    // ───── المكدس ─────
    /// `أ ←`
    Pop "POP" None;
    /// `أ ← أ أ`
    Dup "DUP" None;
    /// `أ ب ← أ ب أ ب`
    DupTwo "DUP_TWO" None;
    /// `أ ب ← ب أ`
    Swap "SWAP" None;
    /// `أ ب ج ← ج أ ب`
    RotThree "ROT_THREE" None;

    /// `← قيمة`: نسخة من القيمة التي تبعد هذا القدر عن القمة.
    Pick "PICK" Distance;

    // ───── الحساب والمقارنة ─────
    /// `أ ب ← ناتج`، وكذلك أخواتها.
    Add "ADD" None;
    Sub "SUB" None;
    Mul "MUL" None;
    Div "DIV" None;
    FloorDiv "FLOOR_DIV" None;
    Mod "MOD" None;
    Pow "POW" None;
    Union "UNION" None;
    Intersect "INTERSECT" None;
    /// `قديم زيادة ← ناتج`. القائمة تُمدد في مكانها: `قديم زيادة ←` مع قفزة تتجاوز الإسناد.
    AddInPlace "ADD_IN_PLACE" Forward;
    /// `أ ← ناتج`
    Neg "NEG" None;
    /// `أ ← ناتج`
    Pos "POS" None;
    /// `منطقي ← منطقي`
    Not "NOT" None;
    /// `أ ب ← منطقي`، وكذلك أخواتها.
    Eq "EQ" None;
    NotEq "NOT_EQ" None;
    Lt "LT" None;
    Gt "GT" None;
    LtEq "LT_EQ" None;
    GtEq "GT_EQ" None;
    In "IN" None;
    NotIn "NOT_IN" None;
    Is "IS" None;
    IsNot "IS_NOT" None;
    /// `أ ← أ`، وخطأ إن لم تكن صح أو خطأ.
    CheckBool "CHECK_BOOL" None;

    // ───── القفزات ─────
    Jump "JUMP" Forward;
    /// `منطقي ←`
    JumpIfFalse "JUMP_IF_FALSE" Forward;
    /// `منطقي ←`
    JumpIfTrue "JUMP_IF_TRUE" Forward;
    /// `منطقي ←`، وتبقى القيمة إن قفزنا.
    JumpIfFalseOrPop "JUMP_IF_FALSE_OR_POP" Forward;
    /// `منطقي ←`، وتبقى القيمة إن قفزنا.
    JumpIfTrueOrPop "JUMP_IF_TRUE_OR_POP" Forward;
    /// `قيمة ←`، وتقفز إن لم تكن فارغة.
    JumpIfSet "JUMP_IF_SET" Forward;
    /// `قيمة ← قيمة`، وتقفز إن كانت «عدم».
    JumpIfNull "JUMP_IF_NULL" Forward;
    /// `قيمة ← قيمة` وتقفز إن لم تكن «عدم»، وإلا `عدم ←`.
    JumpIfValueOrPop "JUMP_IF_VALUE_OR_POP" Forward;
    /// قفزة إلى الخلف، وعندها يُفحص Ctrl+C ويعمل جامع المهملات.
    Loop "LOOP" Back;

    // ───── الدوال ─────
    /// `دالة قيم... ← ناتج`
    Call "CALL" Site;
    /// `دالة كائن قيم... ← ناتج`، والكائن فارغ إن لم تكن الدالة مربوطة.
    CallMethod "CALL_METHOD" Site;
    /// مثل `CallMethod`، وفيها قيم مسماة أو منشورة.
    CallKw "CALL_KW" Site;
    /// `قيمة ← قائمة`: لـ `*القيم`.
    SpreadList "SPREAD_LIST" None;
    /// `قيمة ← قاموس`: لـ `**القيم`.
    SpreadDict "SPREAD_DICT" None;
    /// `ناتج ←`
    Return "RETURN" None;
    ReturnNull "RETURN_NULL" None;
    /// `ناتج ← ناتج`، وخطأ إن لم يكن من النوع المكتوب في رأس الدالة.
    CheckReturn "CHECK_RETURN" None;
    /// `← دالة`
    MakeClosure "MAKE_CLOSURE" Function;

    // ───── الكائنات ─────
    /// `كائن ← قيمة`
    GetAttr "GET_ATTR" Name;
    /// `كائن ← دالة كائن`، دون إنشاء دالة مربوطة.
    GetMethod "GET_METHOD" Name;
    /// `قيمة كائن ←`
    SetAttr "SET_ATTR" Name;
    /// `كائن ←`
    DelAttr "DEL_ATTR" Name;
    /// يحفظ أول قيمة أُعطيت للدالة، لتعرف «الأصل» كائنها.
    SaveThis "SAVE_THIS" Local;
    /// `ذات ← قيمة`
    GetSuper "GET_SUPER" Name;
    /// `ذات ← دالة كائن`
    GetSuperMethod "GET_SUPER_METHOD" Name;
    /// `كائن فهرس ← قيمة`
    GetIndex "GET_INDEX" None;
    /// `قيمة كائن فهرس ←`
    SetIndex "SET_INDEX" None;
    /// `كائن فهرس ←`
    DelIndex "DEL_INDEX" None;
    /// `أ ← أ`، وخطأ إن لم تصلح حداً لتقطيع.
    CheckBound "CHECK_BOUND" None;
    /// `كائن بداية نهاية خطوة ← قيمة`
    GetSlice "GET_SLICE" None;
    /// `قيمة كائن بداية نهاية خطوة ←`
    SetSlice "SET_SLICE" None;
    /// `كائن بداية نهاية خطوة ←`
    DelSlice "DEL_SLICE" None;
    /// `قيم... ← قائمة`
    BuildList "BUILD_LIST" Count;
    /// `قيم... ← صف`
    BuildTuple "BUILD_TUPLE" Count;
    /// `← قاموس فارغ`
    BuildDict "BUILD_DICT" None;
    /// `مفتاح ← مفتاح تجزئة`
    DictKey "DICT_KEY" None;
    /// `مفتاح تجزئة قيمة ←`، إلى القاموس الذي تحتها.
    DictInsert "DICT_INSERT" Distance;
    /// `قيمة ←`، إلى القائمة التي تحتها.
    ListAppend "LIST_APPEND" Distance;
    /// `قيمة ← نص`: للاستيفاء.
    Show "SHOW" None;
    /// `نصوص... ← نص`
    BuildString "BUILD_STRING" Count;
    /// `قيمة ← عناصر...`، وأولها عند القمة.
    Unpack "UNPACK" Count;
    /// `أب؟ ← صنف`
    MakeClass "MAKE_CLASS" Class;
    /// `صنف ← صنف`، بعد إضافة الدالة إليه.
    MakeMethod "MAKE_METHOD" Function;
    /// `صنف ← دالة`: دالة من دوال الصنف، لم تُضف إليه بعد لأن فوقها مزخرفاً.
    MakeOwned "MAKE_OWNED" Function;
    /// `صنف قيمة ← صنف`
    SetClassAttr "SET_CLASS_ATTR" Name;

    // ───── التكرار ─────
    /// `قيمة ← مكرر`
    GetIter "GET_ITER" None;
    /// `مكرر ← مكرر عنصر`، وتقفز بلا عنصر عند انتهائه.
    ForIter "FOR_ITER" Forward;
    /// `مكرر ←`، ويسمح بتغيير المجموعة من جديد.
    EndIter "END_ITER" None;

    // ───── المولدات والانتظار ─────
    /// أول تعليمة في جسم المولد: ينتقل الإطار إلى كائن المولد، ويرجع المولد إلى المستدعي.
    MakeGenerator "MAKE_GENERATOR" None;
    /// `قيم... ← مولد`: تعبير كسول، وقيمه معاملات دالته.
    MakeLazy "MAKE_LAZY" Function;
    /// `قيمة ← قيمة`، وخطأ إن لم يمكن المرور عليها.
    CheckIter "CHECK_ITER" None;
    /// `قيمة ← مُرسَل`: يتوقف المولد هنا، ويكمل بما أُرسل إليه.
    Yield "YIELD" None;
    /// `قيمة ← مصدر`: لـ «أنتج من».
    GetSource "GET_SOURCE" None;
    /// `عملية ← مصدر`: لـ «انتظر».
    GetAwait "GET_AWAIT" None;
    /// `مصدر مُرسَل ← مصدر ناتج`: ناتج جديد من المصدر، أو قفزة ومعها ناتجه الأخير.
    SendNext "SEND_NEXT" Forward;
    /// `مصدر قيمة ← مصدر مُرسَل`: مثل `Yield`، والأخطاء المرسلة تذهب إلى المصدر.
    YieldFrom "YIELD_FROM" None;
    /// `قيمة ← مكرر`: لـ «لكل غير_متزامن».
    GetAsyncIter "GET_ASYNC_ITER" None;
    /// `مكرر ← مكرر عملية`
    AsyncNext "ASYNC_NEXT" None;
    /// الخطأ المعلق نهاية مكرر غير متزامن. غيره يتابع طريقه.
    EndAsyncIter "END_ASYNC_ITER" None;

    // ───── المطابقة ─────
    /// `قيمة ← منطقي`: قائمة أو صف بهذا الطول؟ النصف الأعلى واحد إن كان في النمط نجمة.
    MatchLen "MATCH_LEN" Count;
    /// `قيمة ← عناصر...`، وأولها عند القمة. النصف الأعلى مكان النجمة زائد واحد.
    MatchSplit "MATCH_SPLIT" Count;
    /// `قيمة ← منطقي`: قاموس؟
    MatchDict "MATCH_DICT" None;
    /// `قاموس مفتاح ← قيمة أو فراغ`
    MatchKey "MATCH_KEY" None;
    /// `قاموس مفاتيح... ← قاموس`: ما بقي بعد هذه المفاتيح.
    MatchRest "MATCH_REST" Count;
    /// `قيمة صنف ← منطقي`
    MatchClass "MATCH_CLASS" None;
    /// `كائن ← قيمة أو فراغ`
    MatchAttr "MATCH_ATTR" Name;
    /// `قيمة ←`: لم تطابق أي حالة.
    MatchFail "MATCH_FAIL" None;
    /// `كائن صنف ← قيمة أو فراغ`: خاصية باسم معامل «بناء» الذي رقمه كذا.
    MatchPosition "MATCH_POSITION" Count;

    // ───── الاستثناءات ─────
    /// `قيمة ← كائن خطأ`
    MakeError "MAKE_ERROR" None;
    /// `قيمة ← كائن خطأ أو عدم`
    MakeCause "MAKE_CAUSE" None;
    /// `خطأ ←`
    Raise "RAISE" None;
    /// `خطأ سبب ←`
    RaiseFrom "RAISE_FROM" None;
    /// «ارفع» وحدها.
    RaiseAgain "RAISE_AGAIN" None;
    /// يتابع الخطأ المعلق طريقه، إذ لم يلتقطه أحد هنا.
    Reraise "RERAISE" None;
    /// `أنواع ← منطقي`: هل الخطأ المعلق منها؟ المعامل عدد الأنواع المكتوبة في صف.
    MatchError "MATCH_ERROR" Count;
    /// `← سابق خطأ`: يأخذ الخطأ المعلق ويبدأ معالجته.
    EnterHandler "ENTER_HANDLER" None;
    /// `سابق ←`: انتهت المعالجة.
    ExitHandler "EXIT_HANDLER" None;
    /// `قيمة سبب ←`: نهاية «أخيراً». يتابع الخطأ المعلق إن كان السبب خطأ.
    EndFinally "END_FINALLY" None;
    /// مثلها، لكن إن كان السبب خروجاً (أرجع أو توقف أو تابع) تقفز وتترك القيمتين.
    EndFinallyOr "END_FINALLY_OR" Forward;
    /// `قيمة سبب ←`: خروج من داخل «أخيراً» يلغي ما قبله.
    AbandonFinally "ABANDON_FINALLY" None;
    /// `كائن ← خروج دخول`: دالتا «مع» مربوطتين بالكائن.
    WithOpen "WITH_OPEN" None;
    /// مثلها لـ «مع غير_متزامن».
    WithOpenAsync "WITH_OPEN_ASYNC" None;
    /// `قيمة سبب خروج ← قيمة سبب خروج نوع خطأ أثر`، وكلها عدم إن لم يكن خطأ معلق.
    WithArgs "WITH_ARGS" None;
    /// `قيمة سبب ناتج ← قيمة سبب`. إن كان الناتج صح يُبتلع الخطأ المعلق.
    WithEnd "WITH_END" None;
    AssertFail "ASSERT_FAIL" None;
    /// `نص ←`
    AssertFailWith "ASSERT_FAIL_WITH" None;
    /// خطأ عرفه المترجم، لكنه لا يقع إلا إن وصل إليه التنفيذ.
    Fail "FAIL" Failure;

    // ───── الوحدات والطرفية التفاعلية ─────
    /// `← وحدة`
    Import "IMPORT" Import;
    /// `← قيمة`
    ImportFrom "IMPORT_FROM" ImportName;
    /// `قيمة ←`: يطبع تمثيلها إلا «عدم».
    PrintResult "PRINT_RESULT" None;
    /// قبل كل جملة، حين يعمل المنقّح وحده. لا تُكتب في غيره.
    Pause "PAUSE" Pause;

    Extended "EXTENDED" High;

    // تعليمات تضعها الآلة وحدها عند تجهيز الشيفرة، مكان «تحميل» تتبعه تعليمات شائعة، فتنفذها معاً
    // إن كانت القيم من الأنواع السريعة. ما بعدها يبقى في مكانه: إن لم تصلح القيم فهي تحميل عادي،
    // فلا يتغير الناتج ولا مكان الخطأ، وتبقى القفزات إلى وسطها صحيحة.
    // «Local» و«Const» مصدر القيمة الثانية، والأولى متغير محلي دائماً.
    ===
    /// تحميلان ثم مقارنة ثم «اقفز إن كان خطأ».
    TestLocal;
    TestConst;
    /// تحميلان ثم حساب.
    MathLocal;
    MathConst;
    /// تحميل، ثم حساب مع ما على القمة.
    TopMathLocal;
    TopMathConst;
    /// تحميل قائمة وفهرس، ثم قراءة العنصر.
    ItemLocal;
    ItemConst;
    /// تحميل فهرس، ثم قراءة العنصر من القائمة التي على القمة.
    TopItemLocal;
    /// تحميل كائن، ثم قراءة حقل منه.
    FieldLocal;
}

impl Op {
    pub fn from_byte(b: u8) -> Option<Op> {
        Op::ALL.get(b as usize).copied()
    }

    /// لا يصل التنفيذ إلى التعليمة التي بعدها.
    pub fn ends(self) -> bool {
        matches!(
            self,
            Op::Jump
                | Op::Loop
                | Op::Return
                | Op::ReturnNull
                | Op::Raise
                | Op::RaiseFrom
                | Op::RaiseAgain
                | Op::Reraise
                | Op::MatchFail
                | Op::AssertFail
                | Op::AssertFailWith
                | Op::Fail
        )
    }

    pub fn jumps(self) -> bool {
        matches!(self.operand(), Operand::Forward | Operand::Back)
    }
}
