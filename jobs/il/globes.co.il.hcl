job "globes.co.il" {
  enabled  = false
  schedule = "59 3 * * *"
  topics   = ["economy, business and finance"]
  domains  = ["www.globes.co.il"]
  start_urls = [
    "http://www.globes.co.il/",
    "https://www.globes.co.il/webservice/rss/rssfeeder.asmx/FeederNode?iID=585",
    "https://www.globes.co.il/webservice/rss/rssfeeder.asmx/FeederNode?iID=9917",
    "https://www.globes.co.il/webservice/rss/rssfeeder.asmx/FeederNode?iID=1225",
    "https://www.globes.co.il/webservice/rss/rssfeeder.asmx/FeederNode?iID=594",
    "https://www.globes.co.il/webservice/rss/rssfeeder.asmx/FeederNode?iID=829",
    "https://www.globes.co.il/webservice/rss/rssfeeder.asmx/FeederNode?iID=845",
    "https://www.globes.co.il/webservice/rss/rssfeeder.asmx/FeederNode?iID=2007",
    "https://www.globes.co.il/webservice/rss/rssfeeder.asmx/FeederNode?iID=3314",
    "https://www.globes.co.il/webservice/rss/rssfeeder.asmx/FeederNode?iID=3312",
    "https://www.globes.co.il/webservice/rss/rssfeeder.asmx/FeederNode?iID=607",
    "https://www.globes.co.il/webservice/rss/rssfeeder.asmx/FeederNode?iID=821",
    "https://www.globes.co.il/webservice/rss/rssfeeder.asmx/FeederNode?iID=9758",
    "https://www.globes.co.il/webservice/rss/rssfeeder.asmx/FeederNode?iID=3266",
    "https://www.globes.co.il/webservice/rss/rssfeeder.asmx/FeederNode?iID=9010",
    "https://www.globes.co.il/webservice/rss/rssfeeder.asmx/FeederNode?iID=3220",
  ]

  rule {
    id    = "feeds"
    hosts = ["www.globes.co.il"]
    allow = [
      "^/webservice/rss/rssfeeder\\.asmx/FeederNode\\?iID=585$",
      "^/webservice/rss/rssfeeder\\.asmx/FeederNode\\?iID=9917$",
      "^/webservice/rss/rssfeeder\\.asmx/FeederNode\\?iID=1225$",
      "^/webservice/rss/rssfeeder\\.asmx/FeederNode\\?iID=594$",
      "^/webservice/rss/rssfeeder\\.asmx/FeederNode\\?iID=829$",
      "^/webservice/rss/rssfeeder\\.asmx/FeederNode\\?iID=845$",
      "^/webservice/rss/rssfeeder\\.asmx/FeederNode\\?iID=2007$",
      "^/webservice/rss/rssfeeder\\.asmx/FeederNode\\?iID=3314$",
      "^/webservice/rss/rssfeeder\\.asmx/FeederNode\\?iID=3312$",
      "^/webservice/rss/rssfeeder\\.asmx/FeederNode\\?iID=607$",
      "^/webservice/rss/rssfeeder\\.asmx/FeederNode\\?iID=821$",
      "^/webservice/rss/rssfeeder\\.asmx/FeederNode\\?iID=9758$",
      "^/webservice/rss/rssfeeder\\.asmx/FeederNode\\?iID=3266$",
      "^/webservice/rss/rssfeeder\\.asmx/FeederNode\\?iID=9010$",
      "^/webservice/rss/rssfeeder\\.asmx/FeederNode\\?iID=3220$",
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
    country = "IL"
  }
}
