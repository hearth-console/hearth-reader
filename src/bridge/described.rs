//! Describes things to QML.

use cxx_qt_lib::{
    QList, QMap, QMapPair_QString_QVariant, QString, QStringList, QVariant, QVariantValue,
};

/// What QML reads as an object.
#[derive(Default, Clone)]
pub struct Described(pub QMap<QMapPair_QString_QVariant>);

impl Described {
    pub fn with(mut self, name: &str, value: &impl QVariantValue) -> Self {
        self.0.insert(name.into(), QVariant::from(value));
        self
    }

    pub fn text(self, name: &str, text: &str) -> Self {
        self.with(name, &QString::from(text))
    }

    /// Left out when there is none.
    pub fn text_if(self, name: &str, text: Option<&str>) -> Self {
        match text {
            Some(text) => self.text(name, text),
            None => self,
        }
    }

    pub fn number(self, name: &str, number: usize) -> Self {
        self.with(name, &i32::try_from(number).unwrap_or(i32::MAX))
    }

    pub fn texts<'a>(self, name: &str, texts: impl IntoIterator<Item = &'a String>) -> Self {
        let mut list = QStringList::default();
        for text in texts {
            list.append(QString::from(text));
        }
        self.with(name, &list)
    }

    pub fn object(self, name: &str, object: Described) -> Self {
        self.with(name, &object.0)
    }

    pub fn list(self, name: &str, objects: impl IntoIterator<Item = Described>) -> Self {
        let mut list = QList::<QVariant>::default();
        for object in objects {
            list.append(QVariant::from(&object.0));
        }
        self.with(name, &list)
    }
}
