"""scratchy URL Configuration

The `urlpatterns` list routes URLs to views. For more information please see:
    https://docs.djangoproject.com/en/3.0/topics/http/urls/
Examples:
Function views
    1. Add an import:  from my_app import views
    2. Add a URL to urlpatterns:  path('', views.home, name='home')
Class-based views
    1. Add an import:  from other_app.views import Home
    2. Add a URL to urlpatterns:  path('', Home.as_view(), name='home')
Including another URLconf
    1. Import the include() function: from django.urls import include, path
    2. Add a URL to urlpatterns:  path('blog/', include('blog.urls'))
"""

from django.urls import path
from django.contrib import admin
from django.conf.urls import url, include
from django.contrib.auth.models import User
from rest_framework import routers, serializers, viewsets

from rest_framework import permissions
from drf_yasg.views import get_schema_view
from drf_yasg import openapi

from apps.person.views import PersonViewSet, AddressViewSet, EmailViewSet, \
    NationalIDViewSet, PhoneViewSet, UsernameViewSet







# Serializers define the API representation.
class UserSerializer(serializers.HyperlinkedModelSerializer):
    class Meta:
        model = User
        fields = ['url', 'username', 'email', 'is_staff']

# ViewSets define the view behavior.
class UserViewSet(viewsets.ModelViewSet):
    queryset = User.objects.all()
    serializer_class = UserSerializer

# Override defaults
admin.site.site_header = "Scratchy Admin"
admin.site.site_title = "Scratchy Admin Console"
admin.site.index_title = "Welcome to Scratchy Portal"

# Routers automatically determining the URL.
router = routers.DefaultRouter()
router.register(r'users', UserViewSet)
router.register(r'person', PersonViewSet)
router.register(r'address', AddressViewSet)
router.register(r'nid', NationalIDViewSet)
router.register(r'email', EmailViewSet)
router.register(r'phone', PhoneViewSet)
router.register(r'username', UsernameViewSet)

schema_view = get_schema_view(
   openapi.Info(
      title="Scratchy API",
      default_version='v1',
      description="Scratching personal information from the internet",
      terms_of_service="",
      contact=openapi.Contact(email="rangertaha@gmail.com"),
      license=openapi.License(name="MIT License"),
   ),
   public=True,
   permission_classes=(permissions.AllowAny,),
)

urlpatterns = [
    # Add Django admin interface
    path('admin/', admin.site.urls),
    url(r'^account/', include('apps.account.urls')),

    # Add rest framework urls
    url(r'^api/', include(router.urls)),
    url(r'^api-auth/', include('rest_framework.urls', namespace='rest_framework')),
]

# UI API Documentation
urlpatterns += [
   url(r'^swagger(?P<format>\.json|\.yaml)$', schema_view.without_ui(cache_timeout=0), name='schema-json'),
   url(r'^swagger/$', schema_view.with_ui('swagger', cache_timeout=0), name='schema-swagger-ui'),
   url(r'^redoc/$', schema_view.with_ui('redoc', cache_timeout=0), name='schema-redoc'),
]
