use std::sync::LazyLock;

/// An officially assigned ISO 3166-1 country or territory.
#[derive(Clone, Copy)]
pub struct Country {
    pub alpha3: &'static str,
    alpha2: &'static str,
    pub name_en: &'static str,
    pub name_de: &'static str,
}

impl Country {
    pub fn flag(self) -> String {
        self.alpha2
            .bytes()
            .filter_map(|letter| char::from_u32(0x1f1e6 + u32::from(letter - b'A')))
            .collect()
    }
}

pub fn countries() -> &'static [Country] {
    static COUNTRIES: LazyLock<Vec<Country>> = LazyLock::new(|| {
        include_str!("countries.tsv")
            .lines()
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| {
                let mut fields = line.splitn(4, '\t');
                Some(Country {
                    alpha3: fields.next()?,
                    alpha2: fields.next()?,
                    name_en: fields.next()?,
                    name_de: fields.next()?,
                })
            })
            .collect()
    });
    &COUNTRIES
}

pub fn country_for_code(alpha3: &str) -> Option<Country> {
    let list = countries();
    list.binary_search_by_key(&alpha3, |country| country.alpha3)
        .ok()
        .map(|index| list[index])
}
