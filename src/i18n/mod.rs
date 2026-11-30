use std::fmt::{self, Display};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    Russian,
    English,
    Spanish,
    German,
}

impl Language {
    pub const ALL: [Self; 4] = [Self::Russian, Self::English, Self::Spanish, Self::German];

    pub fn name(self) -> &'static str {
        ["Русский", "English", "Español", "Deutsch"][self as usize]
    }

    pub fn date_format(self) -> &'static str {
        match self {
            Self::English | Self::Spanish => "%d/%m/%Y",
            Self::Russian | Self::German => "%d.%m.%Y",
        }
    }
}

macro_rules! messages {
    ($($key:ident => [$($value:literal),+ $(,)?],)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Text { $($key,)+ }

        impl Text {
            pub fn get(self, language: Language) -> &'static str {
                let options: [&str; 4] = match self {
                    $(Self::$key => [$($value),+],)+
                };
                options[language as usize]
            }
        }
    };
}

include!("catalog.rs");

impl Text {
    pub fn format(self, language: Language, values: &[&dyn Display]) -> String {
        interpolate(self.get(language), values)
    }

    pub fn with(self, values: &[&dyn Display]) -> AppError {
        AppError {
            text: self,
            values: values.iter().map(|value| value.to_string()).collect(),
            previous: None,
        }
    }
}

fn interpolate(template: &str, values: &[impl Display]) -> String {
    use std::fmt::Write;

    let mut parts = template.split("{}");
    let mut message = parts.next().unwrap_or_default().to_owned();
    for (index, part) in parts.enumerate() {
        if let Some(value) = values.get(index) {
            let _ = write!(&mut message, "{value}");
        }
        message.push_str(part);
    }
    message
}

#[derive(Clone, Debug)]
pub struct AppError {
    text: Text,
    values: Vec<String>,
    previous: Option<Box<Self>>,
}

impl AppError {
    pub fn after(mut self, previous: Self) -> Self {
        self.previous = Some(Box::new(previous));
        self
    }

    pub fn localized(&self, language: Language) -> String {
        let message = interpolate(self.text.get(language), &self.values);
        if let Some(previous) = &self.previous {
            format!("{} {message}", previous.localized(language))
        } else {
            message
        }
    }
}

impl From<Text> for AppError {
    fn from(text: Text) -> Self {
        text.with(&[])
    }
}

impl Display for AppError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.localized(Language::default()))
    }
}
