job "felesteen.news" {
  enabled  = false
  schedule = "51 1 * * *"
  domains  = ["felesteen.news"]
  start_urls = [
    "https://felesteen.news/",
    "https://felesteen.news/rss/category/all",
    "https://felesteen.news/rss/category/25",
    "https://felesteen.news/rss/category/11",
    "https://felesteen.news/rss/category/4",
    "https://felesteen.news/rss/category/5",
    "https://felesteen.news/rss/category/13",
    "https://felesteen.news/rss/category/32",
    "https://felesteen.news/rss/category/26",
    "https://felesteen.news/rss/category/31",
    "https://felesteen.news/rss/category/29",
    "https://felesteen.news/rss/category/28",
    "https://felesteen.news/rss/category/18",
    "https://felesteen.news/rss/category/19",
    "https://felesteen.news/rss/category/17",
    "https://felesteen.news/rss/category/16",
    "https://felesteen.news/rss/category/3",
    "https://felesteen.news/rss/category/7",
  ]

  rule {
    id    = "feeds"
    hosts = ["felesteen.news"]
    allow = [
      "^/rss/category/all$",
      "^/rss/category/25$",
      "^/rss/category/11$",
      "^/rss/category/4$",
      "^/rss/category/5$",
      "^/rss/category/13$",
      "^/rss/category/32$",
      "^/rss/category/26$",
      "^/rss/category/31$",
      "^/rss/category/29$",
      "^/rss/category/28$",
      "^/rss/category/18$",
      "^/rss/category/19$",
      "^/rss/category/17$",
      "^/rss/category/16$",
      "^/rss/category/3$",
      "^/rss/category/7$",
    ]
    content_types = ["xml"]
  }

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
    country = "PS"
  }
}
