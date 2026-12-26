job "idnes.cz" {
  title    = "iDNES.cz"
  lang     = "cs"
  enabled  = false
  schedule = "12 12 * * *"
  domains  = ["www.idnes.cz", "servis.idnes.cz"]
  start_urls = [
    "https://servis.idnes.cz/rss.aspx?c=zpravodaj",
    "https://www.idnes.cz/",
    "https://www.idnes.cz/zpravy",
  ]

  rule {
    id            = "josl6s1x3s"
    hosts         = ["servis.idnes.cz"]
    allow         = ["^/rss\\.aspx\\?c=zpravodaj$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    hosts         = ["www.idnes.cz"]
    allow         = ["^/[a-z0-9/-]+/[a-z0-9-]+\\.A\\d{6}_\\d{6}_[a-z0-9_-]+$"]
    deny          = ["^/premium/"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "zmkhvurzhe"
    hosts         = ["www.idnes.cz"]
    allow         = ["^/$", "^/(zpravy|zpravy/domaci|zpravy/zahranicni|ekonomika|kultura|sport)$"]
    content_types = ["html"]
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

  extractor "article" {
    extends = "article"

    prop "title" {
      selector {
        kind     = "css"
        value    = "h1[itemprop=name], h1.arttit"
        priority = 3
        transform "trim" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$..headline"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:title']@content"
        priority = 1
      }
    }

    prop "description" {
      selector {
        kind     = "css"
        value    = "div.opener"
        priority = 4
        transform "trim" {
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:description']@content"
        priority = 3
      }
      selector {
        kind     = "attr"
        value    = "meta[name='description']@content"
        priority = 2
      }
      selector {
        kind     = "jsonld"
        value    = "$..description"
        priority = 1
      }
    }

    prop "body" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = "div.text > p"
        priority = 1
        transform "trim" {
        }
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = "div.authors [itemprop=name]"
        priority = 6
        transform "trim" {
        }
      }
      selector {
        kind     = "css"
        value    = "div.authors a"
        priority = 5
        transform "trim" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$..author[*].name"
        priority = 4
      }
      selector {
        kind     = "jsonld"
        value    = "$..author.name"
        priority = 3
      }
      selector {
        kind     = "attr"
        value    = "meta[name='author']@content"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:author']@content"
        priority = 1
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind     = "attr"
        value    = "meta[property='article:published_time']@content"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$..datePublished"
        priority = 1
        transform "date" {
        }
      }
    }

    prop "modified" {
      type = "date"
      selector {
        kind     = "attr"
        value    = "meta[property='article:modified_time']@content"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$..dateModified"
        priority = 1
        transform "date" {
        }
      }
    }
  }

  settings {
    page_limit  = 200
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }
}
