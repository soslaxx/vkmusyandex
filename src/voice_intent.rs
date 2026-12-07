#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intent {
    Play(String),
    Resume,
    Pause,
    Next,
    Previous,
    Like,
    Toggle,
    Volume(u16),
    Voice(bool),
    Spectrum(bool),
    Airplay(bool),
    Youtube(bool),
    Release,
    Retry,
}

fn without_activation(text: &str) -> &str {
    text.strip_prefix("алиса,")
        .or_else(|| text.strip_prefix("алиса "))
        .unwrap_or(text)
        .trim()
}

pub fn intent(text: &str) -> Option<Intent> {
    let text = text
        .trim()
        .trim_matches(['.', '!', '?'])
        .to_lowercase()
        .replace('ё', "е");
    let text = without_activation(&text);
    match text {
        "поставь лайк"
        | "лайк"
        | "мне нравится"
        | "лайкни"
        | "лайкни песню"
        | "поставь лайк песне"
        | "добавь в мои аудиозаписи" => return Some(Intent::Like),
        "стоп" | "хватит" | "останови музыку" | "выключи музыку" | "останови воспроизведение" =>
        {
            return Some(Intent::Release);
        }
        "пауза" | "поставь на паузу" => return Some(Intent::Pause),
        "дальше" | "следующий" | "следующий трек" | "следующая песня" | "переключи трек" =>
        {
            return Some(Intent::Next);
        }
        "назад" | "предыдущий трек" | "предыдущая песня" => {
            return Some(Intent::Previous);
        }
        "играй"
        | "продолжи"
        | "продолжай"
        | "продолжи музыку"
        | "продолжай музыку"
        | "включи музыку" => {
            return Some(Intent::Resume);
        }
        _ => {}
    }
    if matches!(
        text,
        "включи мою волну"
            | "вруби мою волну"
            | "запусти мою волну"
            | "поставь мою волну"
            | "включи волну"
            | "моя волна"
    ) {
        return Some(Intent::Play("vk:wave".into()));
    }
    let rest = ["включи ", "поставь ", "запусти ", "сыграй "]
        .iter()
        .find_map(|p| text.strip_prefix(p))?
        .trim();
    let music_prefix = [
        "песню ",
        "трек ",
        "музыку ",
        "группу ",
        "исполнителя ",
        "альбом ",
        "плейлист ",
    ];
    let explicit = music_prefix.iter().find_map(|p| rest.strip_prefix(p));
    let query = explicit.unwrap_or(rest).trim().trim_matches('"').trim();
    if query.is_empty() || query.len() > 400 {
        return None;
    }
    let home = [
        "свет",
        "освещение",
        "ламп",
        "люстр",
        "торшер",
        "ночник",
        "розетк",
        "телевизор",
        "тв",
        "кондиционер",
        "вентилятор",
        "обогревател",
        "пылесос",
        "робот",
        "чайник",
        "будильник",
        "таймер",
        "блютуз",
        "bluetooth",
        "режим",
        "экран",
        "микрофон",
        "громк",
        "звук",
        "отоплен",
        "увлажнител",
        "очистител",
        "зарядк",
    ];
    if explicit.is_none()
        && query
            .split_whitespace()
            .any(|word| home.iter().any(|p| word.starts_with(p)))
    {
        return None;
    }
    Some(Intent::Play(query.to_owned()))
}

pub fn native_volume_request(text: &str) -> bool {
    let normalized = text.trim().to_lowercase().replace('ё', "е");
    let text = without_activation(&normalized);
    let mut words = text.split_whitespace();
    let Some(first) = words.next() else {
        return false;
    };
    if matches!(
        first.trim_end_matches(['.', '!', '?']),
        "громче" | "тише" | "погромче" | "потише"
    ) {
        return true;
    }
    if first == "громкость" {
        return words.next().is_some();
    }
    matches!(
        first,
        "сделай"
            | "поставь"
            | "установи"
            | "измени"
            | "увеличь"
            | "уменьши"
            | "добавь"
            | "убавь"
            | "прибавь"
            | "включи"
            | "выключи"
            | "отключи"
    ) && words.next().is_some_and(|word| {
        matches!(
            word,
            "звук" | "громкость" | "громче" | "тише" | "погромче" | "потише"
        )
    })
}
