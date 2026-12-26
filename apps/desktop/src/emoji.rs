//! Os emojis do programa: os lisos do Fluent, da Microsoft, sob a licença MIT.
//!
//! Gerado a partir de `assets/emojis`, com as palavras de busca do Unicode em três idiomas. O que vai
//! para os outros é o próprio emoji, em texto.

use std::collections::HashMap;
use std::sync::LazyLock;

use iced::widget::svg::Handle;

pub struct Emoji {
    pub text: &'static str,
    /// Para achar pelo nome, sem acentos.
    words: &'static str,
    art: &'static [u8],
}

/// Os que ficam à mão ao reagir, antes de a pessoa usar outros.
pub const USUAL: [&str; 6] = ["👍", "❤️", "😂", "😮", "😢", "🔥"];

macro_rules! emojis {
    ($($text:literal $file:literal $words:literal)+) => {
        &[$(Emoji {
            text: $text,
            words: $words,
            art: include_bytes!(concat!("../../../assets/emojis/", $file, ".svg")),
        }),+]
    };
}

/// Sem o sinal que só pede a forma colorida: alguns teclados não o mandam.
fn plain(text: &str) -> String {
    text.chars().filter(|letter| *letter != '\u{fe0f}').collect()
}

fn all() -> impl Iterator<Item = &'static Emoji> {
    GROUPS.iter().flat_map(|group| group.iter())
}

/// O desenho deste emoji. `None` para um que não temos.
pub fn art(text: &str) -> Option<Handle> {
    static ART: LazyLock<HashMap<String, Handle>> =
        LazyLock::new(|| all().map(|it| (plain(it.text), Handle::from_memory(it.art))).collect());
    ART.get(&plain(text)).cloned()
}

/// Em minúsculas e sem acentos: para procurar, e para a ordem alfabética.
pub fn flat(text: &str) -> String {
    let flat = |letter: char| match letter {
        'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
        'é' | 'ê' | 'è' => 'e',
        'í' => 'i',
        'ó' | 'ô' | 'õ' => 'o',
        'ú' | 'ü' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        letter => letter,
    };
    text.to_lowercase().chars().map(flat).collect()
}

/// Os que têm todas estas palavras, ou o começo delas.
pub fn find(text: &str) -> Vec<&'static Emoji> {
    let text = flat(text);
    let typed: Vec<_> = text.split_whitespace().collect();
    let has = |it: &&Emoji| {
        typed.iter().all(|typed| it.words.split(' ').any(|word| word.starts_with(typed)))
    };
    all().filter(has).collect()
}

/// Se a mensagem é só isto: até seis emojis que temos, para aparecerem grandes.
pub fn only(text: &str) -> Option<Vec<&'static Emoji>> {
    let mut rest = text.trim();
    let mut found = Vec::new();
    while !rest.is_empty() {
        // O maior primeiro: um coração em chamas começa como um coração.
        let next = all().filter(|it| rest.starts_with(it.text)).max_by_key(|it| it.text.len())?;
        rest = rest[next.text.len()..].trim_start();
        found.push(next);
    }
    (1..=6).contains(&found.len()).then_some(found)
}

/// Um grupo por aba, na ordem da janela.
pub static GROUPS: [&[Emoji]; 6] = [
    // Rostos
    emojis! {
        "😀" "1f600" "engracado feliz lol rindo risada riso rosto risonho sorridente cheerful cheery face grin grinning happy laugh nice smile smiling teeth cara sonriendo divertido sonrisa"
        "😄" "1f604" "aberta boca engracado feliz haha lol risada riso risonho sorridente sorriso rosto com olhos sorridentes eye eyes face grin grinning happy laugh mouth open smile smiling with abierta cara sonriendo con ojos sonrientes ojo sonrisa"
        "😁" "1f601" "feliz olho olhos sorrindo rindo rosto contente com sorridentes sorridente sorriso aberto beaming eye eyes face grin grinning happy nice smile smiling teeth with cara radiante con ojos sonrientes ojo risa sonrisa"
        "😆" "1f606" "gargalhada gargalhando hahaha kkk olhos fechados rir rosto risonho com semicerrados sorriso estilo closed eyes face grinning haha happy laugh lol mouth open rofl smile smiling squinting abierta boca cara sonriendo con los ojos cerrados risa"
        "😅" "1f605" "estressada estressado nervoso rindo rosto risonho com gota suor sorriso frio mas suando cold dejected excited face grinning mouth nervous open smile smiling stress stressed sweat with cara sonriendo con sudor risa"
        "🤣" "1f923" "chao choro engracada feliz gargalhada haha kkk lagrimas rindo rir risada rolando crying face floor funny happy hehe hilarious joy laugh lmao lol rofl roflmao rolling tear the laughing cara revolviendose risa carcajada ojos cerrados"
        "😂" "1f602" "alegria chorando rir engracada engracado gargalhada hahaha kkk lagrimas rosto com crying face feels funny haha happy hehe hilarious joy laugh lmao lol rofl roflmao tear with tears cara llorando risa felicidad lagrima"
        "🙂" "1f642" "feliz rosto levemente sorridente sorrindo sorriso leve face happy slightly smile smiling cara sonriendo ligeramente sonrisa"
        "🙃" "1f643" "cabeca para baixo rosto invertido face hehe smile upside-down cara reves"
        "😉" "1f609" "flerte piscada rosto com olho piscando face flirt heartbreaker sexy slide tease wink winking winks cara guinando ojo guino"
        "😊" "1f60a" "alegre encabulada envergonhada feliz fofo ruborizar satisfeita sim sorriso vergonha rosto sorridente com olhos sorridentes blush eye eyes face glad satisfied smile smiling with cara con ojos sonrientes ojo rubor sonrisa"
        "😇" "1f607" "anjinho anjo aureola inocente rosto sorridente com sorriso angel angelic angels blessed face fairy fairytale fantasy halo happy innocent peaceful smile smiling spirit tale with cara sonriendo con sonrisa"
        "🥰" "1f970" "amando amei amo apaixonada coracao crush paixao romance rosto sorridente com coracoes adore face heart hearts ily love smile smiling you with adorar amor cara sonriendo con corazones enamorada enamorado"
        "😍" "1f60d" "amor apaixonado coracao olhar olhos paixao romance rosto sorridente com 143 bae eye face feels heart-eyes hearts ily kisses love romantic smile xoxo smiling with cara sonriendo con ojos corazon sonrisa"
        "🤩" "1f929" "estrela gargalhando olhos rosto com olhar maravilhado super animada animado feliz superanimada superanimado superfeliz excited eyes face grinning smile star star-struck starry-eyed wow cara sonriendo con estrellas sonrisa"
        "😘" "1f618" "beijo flerte jogando beijos mandando rosto adorbs bae blowing face flirt heart ily kiss love lover miss muah romantic smooch xoxo you beso cara lanzando"
        "😋" "1f60b" "apetitoso comida gostosa delicioso gostoso nham rosto com sorriso saboreando saboroso delicious eat face food full hungry savor smile smiling tasty yum yummy savoring cara hambre rico"
        "😛" "1f61b" "lingua para fora rosto com mostrando awesome cool face nice party stuck-out sweet tongue with cara sacando lengua"
        "😜" "1f61c" "brincadeira lingua para fora com piscadela piscando mostrando provocacao rosto crazy epic eye face funny joke loopy nutty party stuck-out tongue wacky weirdo wink winking yolo with cara sacando lengua guinando ojo guino"
        "🤪" "1f92a" "cara maluco doida doido excentrico grande louca louco olhar olho pequeno rosto bizarro crazy eye eyes face goofy large small zany loco ojo"
        "😝" "1f61d" "eca horrivel lingua para fora com olhos fechados rosto semicerrados closed eye eyes face gross horrible omg squinting stuck-out taste tongue whatever yolo with cara con ojos cerrados lengua fuera ojo sabor"
        "🤑" "1f911" "avarenta caro cifrao dinheiro ganancia grana rica riqueza rosto com cifroes face money money-mouth mouth paid boca cara con lengua dinero"
        "🤗" "1f917" "abraco carinho feliz maos abracando rosto sorrindo face hands hug hugging open smiling with abrazo cara con manos abrazando sonrisa"
        "🤭" "1f92d" "hehe ops risadinha risonho rosto com mao sobre boca sorriso envergonhado vergonha face giggle giggling hand mouth oops realization secret shock sudden surprise whoops with over cara con mano ostras vaya"
        "🤫" "1f92b" "faca silencio fica quieta quieto rosto fazendo sinal face quiet shh shush shushing callado cara pidiendo"
        "🤔" "1f914" "curiosa curioso duvida hmm ideia ideias mao queixo pensando pensativa pensativo rosto chin consider face ponder pondering thinking wondering cara duda"
        "🫡" "1fae1" "boa sorte exercito respeito saudacao senhor sim tropa rosto saudando face good luck ma’am respect salute saluting sir troops yes cara saludando ejercito orden saludo sol vale sim senhor"
        "🤐" "1f910" "boca fechada calada calado quieta quieto rosto com ziper segredo face keep mouth quiet secret shut zip zipper zipper-mouth cara con cerrada cremallera"
        "🤨" "1f928" "cetica ceticismo cetico confusa confuso desconfiada desconfiado desconfianca rosto com sobrancelha levantada disapproval disbelief distrust emoji eyebrow face hmm mild raised skeptic skeptical skepticism surprise what with cara con ceja alzada esceptico"
        "😐" "1f610" "neutro putz rosto sem emocao comentarios reacao awkward blank deadpan expressionless face fine jealous meh neutral shade straight unamused unhappy unimpressed whatever cara inexpresivo"
        "😑" "1f611" "aff inespressiva inespressivo nada dizer rosto inexpressivo sem comentarios expressao tanto faz awkward dead expressionless face fine inexpressive jealous meh not omg straight unhappy unimpressed whatever cara sin expresion inexpresion inexpresiva inexpresivo"
        "😶" "1f636" "calada calado quieto rosto sem boca comentarios palavras awkward blank expressionless face mouth mouthless mute quiet secret silence silent speechless without callado cara sin silencio"
        "😏" "1f60f" "flerte rosto com sorriso maroto maldoso malicioso suspeito boss dapper face flirt homie kidding leer shade slick sly smirk smug snicker suave suspicious swag smirking cara sonriendo con superioridad listillo"
        "😒" "1f612" "aff blase nada engracado nao achou graca esta feliz rosto aborrecido que quem bored face fine jealous jel jelly pissed smh ugh uhh unamused unhappy weird whatever cara desaprobacion insatisfaccion rechazo"
        "🙄" "1f644" "olhando para cima olhos revirando rolando rosto com revirados tanto faz virando eyeroll eyes face rolling shade ugh whatever with cara con ojos blanco frustracion vueltos"
        "😬" "1f62c" "careta fazendo rosto expressando desagrado sem graca awk awkward dentist face grimace grimacing grinning smile smiling cara haciendo una mueca"
        "🤥" "1f925" "mentindo mentira mentiroso nariz crescendo pinocchio pinoquio rosto face liar lie lying cara pinocho"
        "😌" "1f60c" "alivio paz rosto aliviado zen calm face peace relief relieved cara"
        "😔" "1f614" "abatido chateado deprimido desanimado pensativo pra baixo rosto awful bored dejected died disappointed face losing lost pensive sad sucks alicaido cara desanimada"
        "😪" "1f62a" "cara sono rosto com sonolento crying face good night sad sleep sleeping sleepy tired sueno dormir"
        "🤤" "1f924" "babando babar rosto salivando drooling face baba babeando cara"
        "😴" "1f634" "boa noite cama cansada cansado cochilo dormindo dormir rosto soneca sono zzz bed bedtime face good goodnight nap night sleep sleeping tired whatever yawn cara durmiendo dormido sueno"
        "😷" "1f637" "doente gripado mascara medica resfriado rosto com cold dentist dermatologist doctor face germs mask medical medicine sick with cara con mascarilla enfermo malo"
        "🤒" "1f912" "cama doente febre febril rosto com termometro face ill sick thermometer with cara con enfermo malo"
        "🤕" "1f915" "acidentado doente ferimento machucado rosto com atadura cabeca curativos bandage face head-bandage hurt injury ouch with cara con cabeza vendada dolor herida venda"
        "🤢" "1f922" "doente enjoado enjoo nausea rosto nauseado vomito face gross nasty nauseated sick vomit cara nauseas vomitar"
        "🤮" "1f92e" "doente nojenta nojento nojo rosto vomitando vomito barf face gross puke sick spew throw vomit vomiting cara enfermo malo vomitar"
        "🤧" "1f927" "cama doente espirrando espirro gripado resfriado rosto face fever flu gesundheit sick sneeze sneezing cara estornudando estornudar estornudo panuelo"
        "🥵" "1f975" "calor febre febril insolacao lingua fora ofegante quente rosto fervendo vermelho suando suor dying face feverish heat hot panting red-faced stroke sweating tongue cara con roja fiebre golpe sudor"
        "🥶" "1f976" "abaixo zero azul congelando congelei frio gelado gelido glacial rosto blue blue-faced cold face freezing frostbite icicles subzero teeth cara con congelada congelado helado"
        "🥴" "1f974" "alcoolizado bebada bebado boca ondulada embriagada embriagado intoxicado olhos tortos rosto tonta tonto dizzy drunk eyes face intoxicated mouth tipsy uneven wavy woozy atontado cara grogui entonado mareado"
        "😵" "1f635" "acabado atordoado doente morto rosto tontura crossed-out dead dizzy eyes face feels knocked out sick tired with cara mareada mareo"
        "🤯" "1f92f" "cabeca chocada chocado chocante choque explodindo incrivel perplexo surpreendente surpresa surpreso blown explode exploding head mind mindblown shocked way cabeza explotando explosion"
        "🤠" "1f920" "cara cauboi cowboy rosto com chapeu sertanejo vaqueiro cowgirl face hat con sombrero vaquero vaquera"
        "🥳" "1f973" "animacao aniversario apito chapeu comemoracao comemorar feliz festa lingua sogra parabens rosto festivo viva bday birthday celebrate celebration excited face happy hat hooray horn party partying capirote cara fiesta celebracion gorro matasuegras"
        "🥸" "1f978" "bigode disfarce espiao incognito nariz oculos pessoa rosto disfarcado sobrancelha disguise eyebrow face glasses moustache mustache nose person spy tache tash disguised cara disfrazada careta disfraz disimulo gafas"
        "😎" "1f60e" "muito sol boa oculos escuros rosto sorridente com sorrindo sorriso legal awesome beach bright bro chilling cool face rad relaxed shades slay smile style sunglasses swag win smiling with cara sonriendo con gafas guay"
        "🤓" "1f913" "cdf esperto estudioso inteligencia inteligente nerd oculos grau rosto sabe tudo sabe-tudo brainy clever expert face geek gifted glasses intelligent smart cara empollon friki friqui"
        "🧐" "1f9d0" "conservador rosto com monoculo classy face fancy monocle rich stuffy wealthy with aristocratico cara con estirado"
        "😕" "1f615" "confuso indeciso nao entendi tenho certeza rosto befuddled confused confusing dunno face frown meh not sad sorry sure cara confusion"
        "😟" "1f61f" "decepcionado preocupado rosto anxious butterflies face nerves nervous sad stress stressed surprised worried worry cara preocupada preocupacion"
        "🙁" "1f641" "rosto meio triste tristeza tristinho face frown frowning sad slightly cara con ceno ligeramente fruncido"
        "😮" "1f62e" "boca aberta boquiaberto empatia pasmo rosto com believe face forgot mouth omg open shocked surprised sympathy unbelievable unreal whoa wow you with cara con abierta"
        "😲" "1f632" "chocado estupefato rosto espantado totalmente astonished cost face omg shocked totally way alucinado asombrado cara asombrada pasmado"
        "😳" "1f633" "atordoado deslumbrado horrorizado impressionado rosto ruborizado vergonha amazed awkward crazy dazed dead disbelief embarrassed face flushed geez heat hot impressed jeez what wow cara sonrojada colorado sonrojado"
        "🥺" "1f97a" "implorando olhar cachorrinho olhos grandes perdao por favor que nao rosto triste begging big eyes face mercy not pleading please pretty puppy sad why cara suplicante implorar ojos adorables piedad"
        "😨" "1f628" "ansiedade assustado com medo preocupado rosto amedrontado afraid anxious blame face fear fearful scared worried asustado cara asustada miedo miedoso"
        "😰" "1f630" "boca aberta nervoso rosto ansioso com gota suor azul frio suando anxious blue cold eek face mouth nervous open rushed scared sweat yikes with ansiedad cara con sudor"
        "😥" "1f625" "aliviado decepcionado nao rosto triste ufa triste mas anxious call close complicated disappointed face not relieved sad sweat time whew but cara pero aliviada menos mal"
        "😢" "1f622" "chorando choro lagrimas rosto triste awful cry crying face feels miss sad tear unhappy cara llorando lagrima llorar"
        "😭" "1f62d" "chorando alto chorar infeliz lagrimas rosto aos berros triste bawling cry crying face loudly sad sob tear tears unhappy cara llorando fuerte lagrima llorar"
        "😱" "1f631" "assustada assustado gritando grito medo rosto susto temeroso epic face fear fearful munch scared scream screamer screaming shocked surprised woah asustado cara miedo panico"
        "😖" "1f616" "bravo frustrado indignado perplexo rosto annoyed confounded confused cringe distraught face feels frustrated mad sad cara frustracion"
        "😣" "1f623" "concentracao concentrado dor cabeca foco perseveranca perseverante rosto concentrate concentration face focus headache persevere persevering cara desesperada desesperacion frustracion"
        "😞" "1f61e" "decepcao desapontado desapontamento rosto decepcionado triste awful blame dejected disappointed face fail losing sad unhappy cara decepcionada decepcion"
        "😓" "1f613" "rosto cabisbaixo com gota suor frio suando close cold downcast face feels headache nervous sad scared sweat yikes with cara con sudor"
        "😩" "1f629" "aborrecido cansado cansei decepcionado desolado exausto infeliz perdi rosto crying face fail feels hungry mad nooo sad sleepy tired unhappy weary agotado cara agotada"
        "😫" "1f62b" "cansado desesperado exausto rosto cost face feels nap sad sneeze tired cara cansada"
        "🥱" "1f971" "bocejo cansada cansado com sono entediada entediado rosto bocejando zzz bedtime bored face goodnight nap night sleep sleepy tired whatever yawn yawning aburrido bostezo cara dormido sueno"
        "😤" "1f624" "brava bravo furiosa furioso irritada irritado rosto soltando vapor pelo nariz fumaca triunfo vitoria anger angry face feels fume fuming furious fury mad nose steam triumph unhappy won with from cabreo cara resoplando enfado"
        "😡" "1f621" "bravo furioso irado rosto vermelho zangado anger angry enraged face feels mad maddening pouting rage red shade unhappy upset cabreo cara cabreada enfadado furia"
        "😠" "1f620" "irado rosto zangado anger angry blame face feels frustrated mad maddening rage shade unhappy upset cara enfadada enfadado histerico"
        "🤬" "1f92c" "boca censurado fala mal rosto rude simbolos xingando com censor cursing cussing face mad mouth pissed swearing symbols with cara con maldecir palabrota simbolo"
        "😈" "1f608" "cara chifres diabinho diabo malicia rosto roxa sorridente sorriso com demon devil evil face fairy fairytale fantasy horns purple shade smile smiling tale with sonriendo con cuernos demonio sonrisa"
        "👿" "1f47f" "bravo chifres demonio diabinho diabo rosto zangado com angry demon devil evil face fairy fairytale fantasy horns imp mischievous purple shade tale with cara enfadada con cuernos diablo"
        "💀" "1f480" "caveira conto corpo fadas morte rosto body dead death face fairy fairytale i’m lmao monster skull tale yolo calavera cara cuento monstruo muerte morri morto dead"
        "💩" "1f4a9" "coco estrume excremento fezes pilha comic doo dung face fml monster pile poo poop smelly smh stink stinks stinky turd caca con ojos mierda mojon"
        "🤡" "1f921" "cara circo engracado palhaco piada rosto clown face payaso palhacada"
        "👻" "1f47b" "assombracao assombrado buu conto fadas fantasma halloween rosto boo creature excited face fairy fairytale fantasy ghost haunting monster scary silly tale cara criatura cuento monstruo"
        "👽" "1f47d" "alienigena extraterrestre ovni rosto alien creature extraterrestrial face fairy fairytale fantasy monster space tale ufo cara criatura"
        "👾" "1f47e" "alien et extraterrestre game invasores monstro ovni pixelado alienigena creature extraterrestrial face fairy fairytale fantasy gamer games monster pixelated space tale ufo cara criatura monstruo"
        "🤖" "1f916" "monstro robo robotizado rosto face monster robot cara monstruo"
        "🫠" "1fae0" "calor derretendo derreter desaparecer dissolver envergonhada haha quente sarcasmo sarcastica vergonha rosto disappear dissolve embarrassed face heat hot liquid lol melt melting sarcasm sarcastic cara derritiendose derretido derretirse fundirse liquido"
        "🫣" "1fae3" "cativada cativado envergonhada envergonhado esconder espiadinha espiando espiar olhar fixamente rosto com olho smiley timida timido vergonha captivated embarrass eye face hide hiding peek peeking peep scared shy stare with cara tapada con ojo fascinado mirar vistazo"
        "🫢" "1fae2" "assustada chocada descrenca choque espanto nossa omg passada quieta surpresa temor rosto com olhos abertos mao sobre boca amazement awe disbelief embarrass eyes face gasp hand mouth open over quiet scared shock surprise with and alucinar asombro cara con ojos abiertos tapada increible sorpresa verguenza"
        "🥹" "1f979" "admiracao alegria chorar com raiva emocao gratidao iti malia lagrimas orgulho por favor resistir tristeza rosto segurando admiration aww back cry embarrassed face feelings grateful gratitude holding joy please proud resist sad tears cara aguantandose las emocion emocionado llorar orgulloso triste"
    },
    // Gestos
    emojis! {
        "👍" "1f44d" "beleza cima concordo dedao joia mao polegar sim sinal valeu para good hand like thumb yes thumbs arriba mano pulgar hacia senal"
        "👎" "1f44e" "dedao para baixo desaprovacao desaprovado mao nao gostei polegar ruim sinal bad dislike down good hand nope thumb thumbs abajo mano pulgar hacia senal"
        "👏" "1f44f" "aplauso bom trabalho maos aplaudindo palmas parabens sinal applause approval awesome clap congrats congratulations excited good great hand homie job nice prayed well yay clapping hands aplaudir manos aplaudiendo senal"
        "🙌" "1f64c" "ambas maos comemoracao levantando para comemorar cima viva celebration gesture hand hands hooray praise raised raising celebracion gesto hurra mano manos levantadas celebrando"
        "🫶" "1faf6" "amei amo voce amor coracao mao maos hands heart love you manos formando corazon"
        "🤝" "1f91d" "aperto maos combinado cumprimento agreement deal hand handshake meeting shake acuerdo apreton manos"
        "🙏" "1f64f" "gesto mao maos juntas reza rezando rezar appreciate ask beg blessed bow cmon five folded gesture hand high please pray thanks thx hands gracias mano manos oracion orar por favor"
        "👋" "1f44b" "acenando aceno ate mais esta ai flw mao ola tai tchau bye cya g2g greetings gtg hand hello hey later outtie ttfn ttyl wave you waving agitar mano saludando saludar saludo"
        "✋" "270b" "cinco erguida high five levantada mao papel pare toca aqui hand raised stop choca esos mano"
        "✌️" "270c" "beleza mao paz sim vitoria hand peace victory mano con senal victoria"
        "🤞" "1f91e" "boa sorte cruzados dedos mao torcendo cross crossed finger fingers hand luck cruzar mano suerte"
        "🤟" "1f91f" "amor gesto mao amo te amo fingers gesture hand ily love love-you three you quiero mano"
        "🤘" "1f918" "chifres dedos mao metal rock saudacao finger hand horns rock-on sign the cuernos dedo mano haciendo signo"
        "🤙" "1f919" "legal ligar mao liga sinal me liga call hand hang loose shaka llamar mano haciendo gesto menique pulgar"
        "👌" "1f44c" "beliscar certo concordo mao otimo rude sinal sinalizando awesome bet dope fleek fosho got gotcha hand legit okay pinch rad sure sweet three aprobacion mano senal con"
        "🤏" "1f90f" "beliscar mao pequena quantidade pequeno pouco pouquinho beliscando amount bit fingers hand little pinching small sort mano pellizcando pellizco poco poquito"
        "👈" "1f448" "costas dedo dorso esquerda indicador mao com apontando para backhand finger hand index left point pointing mano con indice izquierda"
        "👉" "1f449" "apontar costas dedo direita dorso indicador mao com apontando para backhand finger hand index point pointing right derecha mano con indice"
        "👆" "1f446" "cima costas dedo para dorso indicador mao com apontando backhand finger hand index point pointing apuntar arriba mano con indice hacia"
        "👇" "1f447" "abaixo costas mao dedo apontado para baixo indicador dorso com apontando embaixo backhand down finger hand index point pointing abajo apuntar mano con indice hacia"
        "☝️" "261d" "dedo apontando para cima indicador mao finger hand index point pointing this apuntar arriba indice hacia mano"
        "✊" "270a" "pedra punho erguido levantado solidariedade clenched fist hand punch raised solidarity cerrado mano punetazo puno alto"
        "👊" "1f44a" "beleza fechado forca mao punho soco ligado absolutely agree boom bro bruh bump clenched correct fist hand knuckle oncoming pound punch rock ttyl punetazo puno cerrado"
        "💪" "1f4aa" "academia biceps contraido engracado forte musculacao musculo arm beast bench bodybuilder bro curls flex gains gym jacked muscle press ripped strong weightlift flexed comic flexionado fuerte"
        "🫵" "1faf5" "apontar cutucar dedo indicador apontando para visualizador mao voce finger hand index pointing poke viewer you the apuntar indice apuntandote"
        "👀" "1f440" "olhando olho olhos rosto body eye eyes face googly look looking omg peep see seeing cara ojos"
        "🧠" "1f9e0" "cerebro inteligencia inteligente brain intelligent smart"
        "👑" "1f451" "acessorio coroa familia real game thrones medieval rainha realeza rei reinado clothing crown family king queen royal royalty win accesorios complementos corona reina rey"
        "🙋" "1f64b" "duvida sei feliz gesto levantando mao levantar pessoa gesture hand here know person pick question raise raising mano persona con levantada"
        "🤦" "1f926" "como assim decepcao decepcionada decepcionado desapontamento descrenca inacreditavel meu deus nao acredito possivel pessoa dececionada again bewilder disbelief exasperation facepalm not omg person shock smh facepalming frente incredulidad mano persona con"
        "🤷" "1f937" "dar ombros duvida ignorancia indiferenca nao sei pessoa dando quem sabe tanto faz doubt dunno guess idk ignorance indifference knows maybe person shrug shrugging whatever who duda encogerse hombros indiferencia persona encogida"
        "💃" "1f483" "bailarina danca dancando flamenco mulher pessoas salsa tango vamos dancar dance dancer dancing elegant festive flair groove let’s woman bailar mujer bailando"
        "🕺" "1f57a" "dancando homem dance dancer dancing elegant festive flair flamenco groove let’s man salsa tango bailar hombre bailando"
        "🏃" "1f3c3" "correndo correr corrida esporte maratona maratonista pessoa pressa fast hurry marathon move person quick race racing run rush speed running carrera deporte maraton persona corriendo"
    },
    // Corações
    emojis! {
        "❤️" "2764" "amor coracao vermelho emotion heart love red corazon emocion rojo"
        "🧡" "1f9e1" "coracao emocao laranja 143 heart orange corazon emocion naranja"
        "💛" "1f49b" "amarelo amor coracao emocao love 143 cardiac emotion heart ily yellow amarillo corazon emocion"
        "💚" "1f49a" "coracao emocao verde 143 emotion green heart ily love romantic corazon emocion"
        "💙" "1f499" "azul coracao emocao 143 blue emotion heart ily love romance corazon emocion"
        "💜" "1f49c" "coracao lilas emocao roxo 143 bestest emotion heart ily love purple corazon emocion morado"
        "🖤" "1f5a4" "coracao negro preto black evil heart wicked corazon"
        "🤍" "1f90d" "branco coracao 143 heart white blanco corazon emocion"
        "🤎" "1f90e" "coracao marrom 143 brown heart corazon emocion marron"
        "💔" "1f494" "amorosa coracao decepcao desilusao emocao partido quebrado rompimento sofrendo sofrimento triste break broken crushed emotion heart heartbroken lonely sad corazon emocion roto"
        "❤️‍🔥" "2764-200d-1f525" "amor chamas coracao sagrado fogo luxuria burn fire heart love lust sacred corazon llamas fuego lujuria pasion"
        "💕" "1f495" "amor aniversario casal coracao dois emocao coracoes 143 anniversary date dating emotion heart hearts ily kisses love loving two xoxo amantes corazon dos corazones"
        "💖" "1f496" "amor brilhante coracao emocao emocionante 143 emotion excited good heart ily kisses morning night sparkle sparkling xoxo brillante corazon emocion"
        "💘" "1f498" "amor coracao cupido emocao flecha flechado paixao romance com 143 adorbs arrow cupid date emotion heart ily love valentine with corazon con emocion"
        "💯" "1f4af" "100 cem certamente certeza conte comigo pontos sem duvida top total agree clearly definitely faithful fleek full hundred keep perfect point score true truth yup points cien puntos pleno cem verdade"
        "💢" "1f4a2" "com raiva emocao engracado simbolo anger angry comic mad symbol upset enfadado enfado"
        "💥" "1f4a5" "colisao emocao engracado explosao simbolo bomb boom collide collision comic explode colision"
        "💫" "1f4ab" "brilhante emocao engracado estrelas olhando para zonzo comic dizzy shining shooting star stars emocion estrella mareo simbolo"
        "💦" "1f4a6" "borrifo com suor emocao engracado pingos splash comic drip droplet droplets drops splashing squirt sweat water wet work workout emocion gotas sudor"
        "💨" "1f4a8" "correr corrida emocao engracado fugir rapidez away cloud comic dash dashing fart fast gone gotta running smoke carrera humo salir corriendo"
        "💬" "1f4ac" "balao conversa dialogo engracado balloon bubble comic dialog message sms speech talk text typing bocadillo conversacion"
        "💤" "1f4a4" "boa noite cansada cansado com sono dormindo dormir emocao engracado roncando zzz comic good goodnight night sleep sleeping sleepy tired simbolo sueno"
        "✨" "2728" "brilhantes brilhos estrelas faiscas magica magic sparkle sparkles star bengala chispas estrellas"
        "⭐" "2b50" "amarela astronomia estrela branca media astronomy medium star stars white estelar estrella"
        "🔥" "1f525" "chama fogo burn fire flame hot lit litaf tool fuego llama brabo quente"
        "🎉" "1f389" "alegria aniversario celebrar comemoracao cone eba festa oba parabens awesome birthday celebrate celebration excited hooray party popper tada woohoo canon confeti celebracion fiesta"
        "🎊" "1f38a" "bola celebracao comemoracao confete eba oba parabens ball celebrate celebration confetti party woohoo confeti celebracion"
    },
    // Jogos
    emojis! {
        "🎮" "1f3ae" "controle game jogo jogos playstation video videogame xbox controller entertainment juego mando videoconsola videojuego gta cs lol jogar"
        "🕹️" "1f579" "atari controle game jogo joystick video videogame juego mando palanca videojuego"
        "🏆" "1f3c6" "campea campeao premio trofeu champion champs prize slay sport trophy victory win winning trofeo"
        "🥇" "1f947" "1o lugar 1º medalha ouro vitoria 1st first gold medal place medalla oro primero"
        "🥈" "1f948" "2o lugar 2º medalha prata segundo 2nd medal place second silver medalla plata"
        "🥉" "1f949" "3o lugar 3º bronze medalha terceiro 3rd medal place third bronce medalla tercero"
        "🎯" "1f3af" "alvo certeiro dardos jogo mira mosca tiro bull bullseye dart direct entertainment game hit target blanco diana juego"
        "🎲" "1f3b2" "dado dados jogo sorte dice die entertainment game juego"
        "♟️" "265f" "peao xadrez truque chess dupe expendable pawn ajedrez peon"
        "🃏" "1f0cf" "baralho carta coringa curinga jogo joker card game wildcard comodin"
        "⚔️" "2694" "arma batalha cruzadas espadas guerra crossed swords weapon"
        "🛡️" "1f6e1" "arma escudo shield weapon defensa"
        "💣" "1f4a3" "bomba emocao engracado explosao explosivo perigo bomb boom comic dangerous explosion hot emocion"
        "🔫" "1f52b" "agua arma ferramenta pistola d’agua revolver gun handgun pistol tool water weapon juguete verano"
        "🚀" "1f680" "espaco foguete veiculo launch rocket rockets space travel cohete espacio vehiculo"
        "🎧" "1f3a7" "entretenimento fone musica ouvido som fones earbud headphone sound auricular cascos"
        "🎤" "1f3a4" "cantar entretenimento karaoke mic microfone musica microphone music sing sound entretenimiento micro microfono"
        "🎵" "1f3b5" "musica nota musical music note sound"
        "🎶" "1f3b6" "musica nota notas musicais music musical note notes sound musicales"
        "🎸" "1f3b8" "guitarra instrumento musical musica guitar instrument music strat"
        "🎬" "1f3ac" "cena claquete entretenimento filme tomada action board clapper movie cine claqueta entretenimiento pelicula"
        "📸" "1f4f8" "camera flash foto fotografia video com with camara con"
        "💻" "1f4bb" "computador laptop notebook pessoal trabalho computer office personal ordenador portatil"
        "⚽" "26bd" "bola futebol jogar ball football futbol soccer sport balon"
        "🏀" "1f3c0" "basquete bola cesta esporte jogo ball basketball hoop sport balon baloncesto canasta deporte"
        "🏎️" "1f3ce" "automobilismo carro corrida car racing zoom carreras coche"
        "🚗" "1f697" "automovel carro veiculo automobile car driving vehicle automovil coche vehiculo"
        "✈️" "2708" "aereo aviao veiculo viajar voar voo aeroplane airplane fly flying jet plane travel aeroplano avion"
        "🎁" "1f381" "comemoracao embrulhado mimo presente birthday bow box celebration christmas gift present surprise wrapped celebracion envoltorio regalo envuelto"
        "💰" "1f4b0" "dinheiro dolares saco bag bank bet billion cash cost dollar gold million money moneybag paid paying pot rich win bolsa dinero"
        "💎" "1f48e" "diamante joia pedra preciosa diamond engagement gem jewel money romance stone wedding gema joya piedra"
    },
    // Bichos e comida
    emojis! {
        "🐱" "1f431" "animal felino gatinho gato rosto cat face kitten kitty pet cara mascota"
        "🐶" "1f436" "animal cachorro rosto adorbs dog face pet puppies puppy cara perro mascota"
        "🐭" "1f42d" "animal camundongo ratinho rato rosto face mouse cara raton"
        "🐰" "1f430" "animal coelho rosto bunny face pet rabbit cara conejo mascota"
        "🦊" "1f98a" "animal bicho raposa rosto face fox cara zorro"
        "🐻" "1f43b" "animal rosto urso bear face grizzly growl honey cara oso"
        "🐼" "1f43c" "animal panda rosto bamboo face cara oso"
        "🦁" "1f981" "animal leao rosto zodiaco alpha face leo lion mane order rawr roar safari strong zodiac cara leon"
        "🐸" "1f438" "animal rosto sapo face frog cara rana"
        "🐵" "1f435" "animal macaco rosto banana face monkey cara mono"
        "🙈" "1f648" "envergonhado macaco nao veja mal nada olhos tapados vergonha que embarrassed evil face forbidden forgot gesture hide monkey omg prohibited scared secret smh watch see-no-evil cara mono con los ojos prohibido"
        "🙉" "1f649" "macaco nao ouca mal ouco ouve nada quero ouvir ouvidos tapados que animal ears evil face forbidden gesture hear listen monkey not prohibited secret shh tmi hear-no-evil cara mono con los oidos prohibido"
        "🙊" "1f64a" "animal boca tapada macaco nao fale nada posso contar falar segredo silencio ups que fala evil face forbidden gesture monkey not oops prohibited quiet secret speak stealth speak-no-evil cara mal mono con prohibido"
        "🐔" "1f414" "animal ave galinha bird chicken ornithology gallina gallinacea pollo"
        "🐧" "1f427" "animal antartica frio pinguim antarctica bird ornithology penguin ave pinguino"
        "🦄" "1f984" "animal rosto unicornio face unicorn cara"
        "🐍" "1f40d" "animal cobra reptil serpente bearer ophiuchus serpent snake zodiac culebra serpiente vibora"
        "🦖" "1f996" "dinossauro t-rex tiranossauro rex dinosaur tyrannosaurus tiranosaurio"
        "🐢" "1f422" "animal tartaruga terrapin tortoise turtle galapago tortuga"
        "🐙" "1f419" "animal oceano octopus polvo creature ocean cefalopodo octopodo pulpo"
        "🦈" "1f988" "peixe tubarao animal fish shark pez tiburon"
        "🐐" "1f410" "animal bode cabra capricornio zodiaco capricorn farm goat milk zodiac caprino chivo goat melhor"
        "🍕" "1f355" "fatia pizza restaurante cheese food hungry pepperoni slice porcion"
        "🍔" "1f354" "burguer cheese hamburguer restaurante burger eat fast food hamburger hungry hamburguesa"
        "🍟" "1f35f" "batata frita comida fast food fome fritas lanchonete restaurante french fries papas patatas"
        "🌭" "1f32d" "cachorro quente cachorro-quente hot dog pao com salsicha vina frankfurter hotdog sausage perrito caliente salchicha"
        "🍿" "1f37f" "balde cinema pipoca corn movie pop popcorn maiz palomitas"
        "🍩" "1f369" "comida donut fome restaurante rosquinha sonho doce breakfast dessert doughnut food sweet berlina pastel rosquilla"
        "🍪" "1f36a" "biscoito bolacha comida cookie doce fome sobremesa chip chocolate dessert sweet dulce galleta pasta postre"
        "🎂" "1f382" "aniversario bolo comemoracao doce feliz festa niver bday birthday cake celebration dessert happy pastry sweet celebracion cumpleanos tarta"
        "🍫" "1f36b" "barra chocolate doce fome bar candy dessert halloween sweet tooth restaurante tableta"
        "🍎" "1f34e" "fruta maca vermelha apple diet food fruit health red ripe manzana poma roja"
        "🍌" "1f34c" "banana fruta fruit potassium platano"
        "🍉" "1f349" "fruta melancia fruit watermelon sandia"
        "🍆" "1f346" "beringela berinjela comida legume vegetal aubergine eggplant vegetable berenjena fruto verdura"
        "🍑" "1f351" "fruta pessego fruit peach durazno melocoton"
        "🌶️" "1f336" "apimentada apimentado pimenta tempero hot pepper chile picante planta"
        "☕" "2615" "cafe cafeina cafezinho cha inverno quente beverage caffeine chai coffee drink hot morning steaming tea bebida caliente"
        "🍺" "1f37a" "bar bebida caneca cerveja chopp gelada happy hour restaurante alcohol ale beer booze drink drinking drinks mug octoberfest oktoberfest pint stein summer cerveza jarra"
        "🍻" "1f37b" "bar caneca cerveja chope chopp restaurante canecas alcohol beer booze bottoms cheers clink clinking drinking drinks mugs cerveza jarra jarras brindando"
        "🍷" "1f377" "bar bebida calice vinho restaurante taca alcohol beverage booze club drink drinking drinks glass restaurant wine copa vino vaso"
        "🧉" "1f9c9" "bebida chimarrao cuia mate terere drink infusion"
    },
    // Símbolos
    emojis! {
        "✅" "2705" "botao check completo feito marca selecao branca verificacao grande verificado button checked checkmark complete completed done fixed mark tick boton verificacion seleccion"
        "❌" "274c" "cancelar multiplicacao multiplicar vermelho xis cancel cross mark multiplication multiply cruz marca tachado tachar"
        "❗" "2757" "exclamacao ponto vermelho pontuacao bang exclamation mark punctuation red exclamacion roja puntuacion signo"
        "❓" "2753" "interrogacao pergunta ponto vermelho pontuacao sinal mark punctuation question red interrogacion roja pregunta puntuacion signo"
        "⚠️" "26a0" "atencao aviso cuidado sinal caution warning advertencia senal"
        "🚫" "1f6ab" "entrada nao proibida proibido simbolo sinal entry forbidden not prohibited smoke entrar pasar prohibicion prohibido"
        "⛔" "26d4" "entrada entre nao placa proibida proibido sinal transito entry fail forbidden not pass prohibited traffic direccion prohibida prohibido senal"
        "🔔" "1f514" "capela sino bell break church sound campana"
        "🔕" "1f515" "mudo notificacao proibido quieto sem som silencio silencioso sino silenciado bell forbidden mute not prohibited quiet silent slash sound with campana con signo cancelacion ruido"
        "🔒" "1f512" "cadeado fechado trancado closed lock locked private candado cerrado cerrar"
        "🔓" "1f513" "aberto cadeado destrancado cracked lock open unlock unlocked abierto abrir candado"
        "🔑" "1f511" "chave senha trancado trancar key keys lock major password unlock contrasena llave"
        "💡" "1f4a1" "eletrica ideia lampada luz quadrinhos tenho uma bulb comic electric idea light bombilla electricidad"
        "📌" "1f4cc" "alfinete tacha collage pin pushpin chincheta tachuela"
        "📎" "1f4ce" "clipe papel paperclip clip"
        "📅" "1f4c5" "calendario data datas calendar date fecha"
        "⏰" "23f0" "alarme atrasada atrasado despertador hora horario relogio alarm clock hours hrs late time waiting alarma reloj"
        "⏳" "23f3" "ampulheta areia cheia contando cima hora relogio tempo done flowing hourglass hours not sand timer waiting yolo reloj con arena cayendo tiempo temporizador"
        "➕" "2795" "cruz mais matematica simbolo adicao sinal maior somar plus mas signo suma"
        "➖" "2796" "diminuir matematica menos simbolo subtracao sinal travessao heavy math minus sign resta signo"
        "♻️" "267b" "reciclagem reclicar simbolo solido universal sinal recycle recycling symbol reciclaje reciclar senal"
        "🆗" "1f197" "botao sim simbolo “ok” button okay boton"
        "🆒" "1f192" "botao cool cool legal simbolo “cool” button boton mola"
        "🆕" "1f195" "botao new new novo simbolo button boton nuevo"
        "🔝" "1f51d" "cima para seta top top simbolo top com arrow homie arriba flecha hacia con"
        "🔴" "1f534" "bola vermelha circulo vermelho grande geometrico circle geometric red geometria rojo"
        "🟢" "1f7e2" "circulo verde circle green"
        "🟡" "1f7e1" "amarelo circulo circle yellow amarillo"
        "🔵" "1f535" "azul bolinha circulo grande geometrico blue circle geometric geometria"
        "🌈" "1f308" "arco-iris chuva clima gay lesbica lgbt lgbtqia+ natureza orgulho queer transgenero genderqueer glbt glbtq lesbian lgbtq lgbtqia nature pride rain rainbow trans transgender weather arcoiris colores lluvia"
        "☀️" "2600" "clima dia claro raios sol solar tempo bright rays space sun sunny weather espacio rayos soleado"
        "🌙" "1f319" "crescente lua crescent moon ramadan space creciente espacio luna"
        "⚡" "26a1" "alta eletricidade natureza perigo relampago sinal tensao danger electric electricity high lightning nature thunder thunderbolt voltage zap alto voltaje electricidad peligro senal"
        "❄️" "2744" "clima floco neve frio cold snow snowflake weather copo nieve"
        "🌍" "1f30d" "africa europa globo mostrando terra earth europe europe-africa globe showing world terraqueo mundo planeta tierra"
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_emoji_is_drawn_found_and_accepted_by_the_server() {
        let mut texts: Vec<_> = all().map(|it| plain(it.text)).collect();
        let count = texts.len();
        assert!(count > 250, "{count}");
        texts.sort();
        texts.dedup();
        assert_eq!(texts.len(), count, "nenhum repetido");
        for it in all() {
            assert!(it.art.starts_with(b"<svg"), "{}", it.text);
            assert!(art(it.text).is_some() && it.words.len() > 3, "{}", it.text);
            assert!(nekoyobu_hub::Reaction::is_emoji(it.text), "{}", it.text);
        }
        assert!(USUAL.iter().all(|it| art(it).is_some()));
        let first = |text: &str| find(text).iter().any(|it| it.text == "🔥");
        assert!(first("fogo") && first("FIRE") && first("fuego") && first("fog"));
        assert!(find("coração").len() > 5 && find("xyzxyz").is_empty());
    }

    #[test]
    fn a_message_of_only_emojis_is_known() {
        let texts = |text| only(text).map(|all| all.iter().map(|it| it.text).collect::<Vec<_>>());
        assert_eq!(texts("❤️‍🔥 🔥"), Some(vec!["❤️‍🔥", "🔥"]));
        assert!(only("").is_none() && only("oi 🔥").is_none());
        assert!(only(&"🔥".repeat(7)).is_none() && only(&"🔥".repeat(6)).is_some());
    }
}
