job "kwnews.co.kr" {
  enabled  = false
  schedule = "2 6 * * *"
  domains  = ["www.kwnews.co.kr"]
  start_urls = [
    "http://www.kwnews.co.kr/",
    "https://www.kwnews.co.kr/subscription",
    "https://www.kwnews.co.kr/brand",
    "https://www.kwnews.co.kr/storyList",
    "https://www.kwnews.co.kr/sectionMain/politics",
    "https://www.kwnews.co.kr/sectionMain/economy",
    "https://www.kwnews.co.kr/sectionMain/society",
    "https://www.kwnews.co.kr/sectionMain/area",
    "https://www.kwnews.co.kr/sectionMain/culture",
    "https://www.kwnews.co.kr/sectionMain/sports",
    "https://www.kwnews.co.kr/sectionMain/person",
  ]

  rule {
    id    = "articles"
    allow = ["^/"]
    deny = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id = "profile"
    allow = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
    content_types = ["html"]
    follow        = false
    extractor     = "person"
  }

  settings {
    page_limit  = 40
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }

  place {
    country  = "KR"
    city     = "Gangwon Province"
    wikidata = "Q41071"
  }
}
