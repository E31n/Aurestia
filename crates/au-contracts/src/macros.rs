/// A struct of a document that people share: a lobby, a skin, the frame of a widget.
///
/// A field written as `name: Type = value` may be missing when reading, and is left out when writing as long as it has
/// that value. A field without a value is required. `pub struct Name: Default` also implements `Default`; then every
/// field needs a value.
macro_rules! document {
    (@write $at:expr, $ty:ty) => { Some(&$at) };
    (@write $at:expr, $ty:ty, $value:expr) => {{
        let usual: $ty = $value;
        ($at != usual).then_some(&$at)
    }};
    (@read $at:expr, $name:expr) => { $at.ok_or_else(|| serde::de::Error::missing_field($name))? };
    (@read $at:expr, $name:expr, $value:expr) => { $at.unwrap_or_else(|| $value) };

    ($(#[$meta:meta])* pub struct $name:ident: Default { $($(#[$fmeta:meta])* pub $field:ident: $ty:ty = $value:expr),+ $(,)? }) => {
        document! { $(#[$meta])* pub struct $name { $($(#[$fmeta])* pub $field: $ty = $value),+ } }

        impl Default for $name {
            fn default() -> Self {
                Self { $($field: $value),+ }
            }
        }
    };

    ($(#[$meta:meta])* pub struct $name:ident { $($(#[$fmeta:meta])* pub $field:ident: $ty:ty $(= $value:expr)?),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq)]
        pub struct $name { $($(#[$fmeta])* pub $field: $ty),+ }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
                #[derive(serde::Serialize)]
                #[serde(rename_all = "camelCase")]
                struct Fields<'a> { $(#[serde(skip_serializing_if = "Option::is_none")] $field: Option<&'a $ty>),+ }
                Fields { $($field: document!(@write self.$field, $ty $(, $value)?)),+ }.serialize(to)
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
                #[derive(serde::Deserialize)]
                #[serde(rename_all = "camelCase", deny_unknown_fields)]
                struct Fields { $(#[serde(default, deserialize_with = "crate::json::field")] $field: Option<$ty>),+ }
                let fields = Fields::deserialize(from)?;
                Ok(Self { $($field: document!(@read fields.$field, stringify!($field) $(, $value)?)),+ })
            }
        }
    };
}
