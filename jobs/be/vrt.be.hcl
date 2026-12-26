job "vrt.be" {
  title    = "VRT NWS"
  lang     = "nl"
  enabled  = false
  schedule = "39 16 * * *"
  domains  = ["www.vrt.be"]
  start_urls = [
    "https://www.vrt.be/vrtnws/nl/",
    "https://www.vrt.be/vrtnws/nl/net-binnen/",
    "https://www.vrt.be/vrtnws/nl/regio/",
  ]

  rule {
    id            = "articles"
    allow         = ["^/vrtnws/nl/\\d{4}/\\d{2}/\\d{2}/[a-z0-9-]+/$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id = "nv45xp1qzg"
    allow = [
      "^/vrtnws/nl/$",
      "^/vrtnws/nl/net-binnen/$",
      "^/vrtnws/nl/regio/[a-z-]*/?$",
      "^/vrtnws/nl/rubrieken/[a-z-]*/?$",
    ]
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
        value    = "h1.prose-article-h1"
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
        value    = "p.prose-article-body-r"
        priority = 1
        transform "trim" {
        }
      }
    }

    prop "authors" {
      type = "list(string)"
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
